//! Text chat endpoints — streaming SSE to local Ollama models with DB persistence.

use std::convert::Infallible;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::IntoResponse;
use axum::Json;
use futures::{Stream, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use luma_llm::{LlmClient, Message, OpenAiClient, Role};
use luma_store::{CallMode, TurnRole};

use crate::error::{ApiError, ApiResult};
use crate::llm_perf::StreamTracker;
use crate::ollama_stream::{self, OllamaChunk};
use crate::state::AppState;

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ChatMessageDto {
    pub role: String,
    pub content: String,
}

#[derive(Debug, Deserialize)]
pub struct SelectModelRequest {
    pub model: String,
}

#[derive(Debug, Deserialize)]
pub struct ChatRequest {
    pub session_id: Option<Uuid>,
    #[serde(default)]
    pub message: Option<String>,
    /// Legacy clients send a full message array; we take the last user turn.
    #[serde(default)]
    pub messages: Option<Vec<ChatMessageDto>>,
    pub model: Option<String>,
    /// When true, search the web via Tavily and inject results into context.
    #[serde(default)]
    pub web_access: Option<bool>,
}

fn user_message_from_request(body: &ChatRequest) -> ApiResult<String> {
    if let Some(text) = body
        .message
        .as_ref()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        return Ok(text.to_string());
    }
    if let Some(messages) = &body.messages {
        for msg in messages.iter().rev() {
            if msg.role.eq_ignore_ascii_case("user") {
                let text = msg.content.trim();
                if !text.is_empty() {
                    return Ok(text.to_string());
                }
            }
        }
    }
    Err(ApiError::bad_request("message must not be empty"))
}

#[derive(Debug, Serialize)]
struct ModelInfo {
    name: String,
    size_gb: Option<f64>,
}

#[derive(Debug, Serialize)]
struct ChatSessionSummary {
    id: Uuid,
    title: Option<String>,
    model: Option<String>,
    started_at: String,
    updated_at: String,
    preview: Option<String>,
}

fn ollama_base_url() -> String {
    std::env::var("OPENAI_BASE_URL").unwrap_or_else(|_| "http://localhost:11434/v1".into())
}

fn ollama_api_key() -> String {
    std::env::var("OPENAI_API_KEY").unwrap_or_else(|_| "ollama".into())
}

fn default_model() -> String {
    std::env::var("OPENAI_MODEL").unwrap_or_else(|_| "llama3.2:3b".into())
}

fn chat_context_turns() -> i64 {
    std::env::var("CHAT_CONTEXT_TURNS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(100)
}

fn build_client(model: &str) -> OpenAiClient {
    OpenAiClient::new(ollama_api_key(), model, ollama_base_url())
}

fn truncate_title(text: &str) -> String {
    let binding = text.replace('\n', " ");
    let one_line = binding.trim();
    if one_line.len() <= 60 {
        one_line.to_string()
    } else {
        format!("{}…", one_line.chars().take(59).collect::<String>())
    }
}

fn turn_role_to_llm(role: &str) -> Option<Role> {
    match role {
        "user" => Some(Role::User),
        "assistant" => Some(Role::Assistant),
        "system" => Some(Role::System),
        _ => None,
    }
}

async fn ensure_text_chat(st: &AppState, session_id: Uuid) -> ApiResult<()> {
    let call = st.store.get_call(session_id).await?;
    if call.mode != CallMode::TextChat.as_str() {
        return Err(ApiError::bad_request("not a text chat session"));
    }
    Ok(())
}

async fn turns_to_messages(st: &AppState, session_id: Uuid) -> ApiResult<Vec<Message>> {
    let turns = st.store.list_turns(session_id).await?;
    let limit = chat_context_turns();
    let skip = turns.len().saturating_sub(limit as usize);
    let mut messages = Vec::new();
    for turn in turns.iter().skip(skip) {
        if let Some(role) = turn_role_to_llm(&turn.role) {
            messages.push(Message {
                role,
                content: turn.text.clone(),
            });
        }
    }
    Ok(messages)
}

fn with_system_prompt(st: &AppState, messages: &mut Vec<Message>) {
    let system_prompt = st.pipeline.system_prompt.trim();
    if !system_prompt.is_empty() && !messages.iter().any(|m| m.role == Role::System) {
        messages.insert(0, Message::system(system_prompt));
    }
}

/// `GET /api/chat/stats` — live / last-run LLM performance metrics.
pub async fn chat_stats(State(st): State<AppState>) -> Json<serde_json::Value> {
    let snap = st.llm_perf.get();
    Json(json!({ "llm": snap }))
}

/// `GET /api/chat/models` — list models available in Ollama.
pub async fn list_models() -> impl IntoResponse {
    let tags_url = ollama_base_url().replace("/v1", "/api/tags");
    let http = reqwest::Client::new();
    let resp = http.get(&tags_url).send().await;

    match resp {
        Ok(r) if r.status().is_success() => {
            let body = r.json::<serde_json::Value>().await.unwrap_or(json!({}));
            let models: Vec<ModelInfo> = body["models"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|m| {
                            let name = m["name"].as_str()?;
                            let size = m["size"].as_u64().map(|b| b as f64 / 1e9);
                            Some(ModelInfo {
                                name: name.to_string(),
                                size_gb: size,
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();

            Json(json!({
                "models": models,
                "default": default_model(),
            }))
        }
        Ok(r) => Json(json!({
            "models": [],
            "default": default_model(),
            "error": format!("ollama returned {}", r.status()),
        })),
        Err(e) => Json(json!({
            "models": [],
            "default": default_model(),
            "error": e.to_string(),
        })),
    }
}

/// `GET /api/chat/sessions` — list saved chat conversations.
pub async fn list_sessions(State(st): State<AppState>) -> ApiResult<Json<serde_json::Value>> {
    let sessions = st.store.list_chat_sessions(50).await?;
    let mut out = Vec::with_capacity(sessions.len());
    for s in sessions {
        let turns = st.store.list_turns(s.id).await?;
        let preview = turns
            .iter()
            .rev()
            .find(|t| t.role == "user" || t.role == "assistant")
            .map(|t| truncate_title(&t.text));
        out.push(ChatSessionSummary {
            id: s.id,
            title: s.title,
            model: s.model,
            started_at: s.started_at.to_rfc3339(),
            updated_at: s.updated_at.to_rfc3339(),
            preview,
        });
    }
    Ok(Json(json!({ "sessions": out })))
}

/// `GET /api/chat/sessions/{id}` — load a session and its messages.
pub async fn get_session(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    ensure_text_chat(&st, id).await?;
    let call = st.store.get_call(id).await?;
    let turns = st.store.list_turns(id).await?;
    Ok(Json(json!({
        "session": call,
        "messages": turns.iter().map(|t| json!({
            "role": t.role,
            "content": t.text,
            "created_at": t.created_at.to_rfc3339(),
        })).collect::<Vec<_>>(),
    })))
}

/// `DELETE /api/chat/sessions/{id}` — delete a chat session.
pub async fn delete_session(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    ensure_text_chat(&st, id).await?;
    st.store.delete_call(id).await?;
    Ok(Json(json!({ "deleted": id })))
}

/// `POST /api/chat/select-model` — unload other models so only one sits in VRAM.
pub async fn select_model(Json(body): Json<SelectModelRequest>) -> ApiResult<Json<serde_json::Value>> {
    let model = body
        .model
        .trim()
        .to_string();
    if model.is_empty() {
        return Err(ApiError::bad_request("model must not be empty"));
    }
    let base = ollama_base_url();
    if ollama_stream::is_ollama_local(&base) {
        ollama_stream::prepare_only_model(&base, &model)
            .await
            .map_err(|e| ApiError::new(StatusCode::BAD_GATEWAY, e.to_string()))?;
    }
    Ok(Json(json!({ "model": model, "active_only": true })))
}

/// `POST /api/chat` — stream assistant tokens as SSE; persists turns to the DB.
pub async fn chat_stream(
    State(st): State<AppState>,
    Json(body): Json<ChatRequest>,
) -> ApiResult<Sse<impl Stream<Item = Result<Event, Infallible>> + Send>> {
    let user_text = user_message_from_request(&body)?;

    let model = body
        .model
        .as_ref()
        .filter(|m| !m.trim().is_empty())
        .cloned()
        .unwrap_or_else(default_model);

    let base_url = ollama_base_url();
    if ollama_stream::is_ollama_local(&base_url) {
        if let Err(e) = ollama_stream::prepare_only_model(&base_url, &model).await {
            tracing::warn!(error = %e, "could not unload other ollama models");
        }
    }

    let session_id = match body.session_id {
        Some(id) => {
            ensure_text_chat(&st, id).await?;
            if body.model.is_some() {
                st.store.update_chat_session(id, None, Some(&model)).await?;
            }
            id
        }
        None => {
            let title = truncate_title(&user_text);
            let call = st.store.create_chat_session(&model, Some(&title)).await?;
            call.id
        }
    };

    st.store
        .insert_turn(session_id, TurnRole::User, &user_text, None, None)
        .await?;

    let call = st.store.get_call(session_id).await?;
    if call.title.is_none() || call.title.as_deref() == Some("") {
        st.store
            .update_chat_session(session_id, Some(&truncate_title(&user_text)), None)
            .await?;
    }
    st.store.touch_chat_session(session_id).await?;

    let mut messages = turns_to_messages(&st, session_id).await?;
    with_system_prompt(&st, &mut messages);

    let web_enabled = body.web_access.unwrap_or(false);
    let web_context = if web_enabled {
        match luma_tools::web::gather_web_context(&user_text).await {
            Ok(ctx) if !ctx.is_empty() => Some(ctx),
            Ok(_) => None,
            Err(e) => {
                tracing::warn!(error = %e, "web search failed");
                None
            }
        }
    } else {
        None
    };

    if let Some(ref ctx) = web_context {
        let web_system = format!(
            "The user enabled web access. Use the following Tavily search summary, results, \
             and extracted page content to answer accurately and thoroughly. \
             Prefer specific facts from the sources over general knowledge. \
             Cite source URLs when relevant. If results are insufficient, say so.\n\n{ctx}"
        );
        if let Some(first) = messages.first_mut() {
            if first.role == Role::System {
                first.content.push_str("\n\n");
                first.content.push_str(&web_system);
            } else {
                messages.insert(0, Message::system(web_system));
            }
        } else {
            messages.insert(0, Message::system(web_system));
        }
    }

    st.llm_perf.begin(&model);
    let tracker = Arc::new(Mutex::new(StreamTracker {
        started: Instant::now(),
        first_token: None,
        chunk_count: 0,
    }));

    let store = st.store.clone();
    let acc = Arc::new(Mutex::new(String::new()));
    let perf = st.llm_perf.clone();
    let model_label = model.clone();
    let ollama_done = Arc::new(Mutex::new(None::<ollama_stream::OllamaDoneStats>));

    let session_event = Event::default()
        .json_data(json!({
            "session_id": session_id,
            "web_search": web_enabled,
            "web_results": web_context.is_some(),
        }))
        .unwrap();

    let base_url = ollama_base_url();
    let mapped: Pin<Box<dyn Stream<Item = Result<Event, Infallible>> + Send>> =
        if ollama_stream::is_ollama_local(&base_url) {
            let stream = ollama_stream::stream_chat(&base_url, &model, &messages)
                .await
                .map_err(|e| ApiError::new(StatusCode::BAD_GATEWAY, e.to_string()))?;
            let acc = acc.clone();
            let perf = perf.clone();
            let model_label = model_label.clone();
            let tracker = tracker.clone();
            let ollama_done = ollama_done.clone();
            Box::pin(stream.filter_map(move |item| {
                let acc = acc.clone();
                let perf = perf.clone();
                let model_label = model_label.clone();
                let tracker = tracker.clone();
                let ollama_done = ollama_done.clone();
                async move {
                    match item {
                        Ok(OllamaChunk::Delta(delta)) => {
                            if let Ok(mut guard) = acc.lock() {
                                guard.push_str(&delta);
                            }
                            if let Ok(mut t) = tracker.lock() {
                                perf.on_delta(&model_label, &mut *t);
                            }
                            let snap = perf.get();
                            let event = Event::default().json_data(json!({
                                "content": delta,
                                "stats": snap,
                            }));
                            Some(Ok(event.unwrap_or_else(|_| {
                                Event::default().data("{\"error\":\"encode\"}")
                            })))
                        }
                        Ok(OllamaChunk::Done(done)) => {
                            if let Ok(mut slot) = ollama_done.lock() {
                                *slot = Some(done);
                            }
                            None
                        }
                        Err(e) => {
                            let event = Event::default().json_data(json!({ "error": e.to_string() }));
                            Some(Ok(event.unwrap_or_else(|_| {
                                Event::default().data("{\"error\":\"encode\"}")
                            })))
                        }
                    }
                }
            }))
        } else {
            let client = build_client(&model);
            let token_stream = client
                .stream_response(&messages)
                .await
                .map_err(|e| ApiError::new(StatusCode::BAD_GATEWAY, e.to_string()))?;
            let acc = acc.clone();
            let perf = perf.clone();
            let model_label = model_label.clone();
            let tracker = tracker.clone();
            Box::pin(token_stream.filter_map(move |item| {
                let acc = acc.clone();
                let perf = perf.clone();
                let model_label = model_label.clone();
                let tracker = tracker.clone();
                async move {
                    match item {
                        Ok(delta) => {
                            if delta.is_empty() {
                                return None;
                            }
                            if let Ok(mut guard) = acc.lock() {
                                guard.push_str(&delta);
                            }
                            if let Ok(mut t) = tracker.lock() {
                                perf.on_delta(&model_label, &mut *t);
                            }
                            let snap = perf.get();
                            let event = Event::default().json_data(json!({
                                "content": delta,
                                "stats": snap,
                            }));
                            Some(Ok(event.unwrap_or_else(|_| {
                                Event::default().data("{\"error\":\"encode\"}")
                            })))
                        }
                        Err(e) => {
                            let event = Event::default().json_data(json!({ "error": e.to_string() }));
                            Some(Ok(event.unwrap_or_else(|_| {
                                Event::default().data("{\"error\":\"encode\"}")
                            })))
                        }
                    }
                }
            }))
        };

    let sse = futures::stream::once(async move { Ok(session_event) })
        .chain(mapped)
        .chain(futures::stream::once(async move {
            let text = acc.lock().map(|g| g.clone()).unwrap_or_default();
            let metrics = if let Ok(slot) = ollama_done.lock() {
                if let Some(ref done) = *slot {
                    if let Ok(t) = tracker.lock() {
                        crate::llm_perf::LlmPerfState::metrics_from_ollama(&model_label, &*t, done)
                    } else {
                        json!({})
                    }
                } else if let Ok(t) = tracker.lock() {
                    crate::llm_perf::LlmPerfState::metrics_from_tracker(&model_label, &*t)
                } else {
                    json!({})
                }
            } else {
                json!({})
            };

            perf.finish_idle();

            let metrics_event = Event::default().json_data(metrics).unwrap();
            if !text.is_empty() {
                if let Err(e) = store
                    .insert_turn(session_id, TurnRole::Assistant, &text, None, None)
                    .await
                {
                    tracing::warn!(error = %e, "failed to persist assistant turn");
                }
                if let Err(e) = store.touch_chat_session(session_id).await {
                    tracing::warn!(error = %e, "failed to touch chat session");
                }
            }
            Ok(metrics_event)
        }))
        .chain(futures::stream::once(async move {
            Ok(Event::default().data("[DONE]"))
        }));

    Ok(Sse::new(sse).keep_alive(KeepAlive::default()))
}
