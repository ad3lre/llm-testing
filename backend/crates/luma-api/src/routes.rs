//! HTTP route handlers (health, simulated calls, calls/turns, settings, metrics,
//! benchmarks, admin event stream).

use std::convert::Infallible;

use axum::extract::{Multipart, Path, State};
use axum::http::StatusCode;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::IntoResponse;
use axum::Json;
use futures::{Stream, StreamExt};
use serde_json::json;
use tokio::sync::mpsc;
use tokio_stream::wrappers::BroadcastStream;
use uuid::Uuid;

use luma_core::CallSession;
use luma_store::{CallMode, CallStatus};
use luma_telephony::decode_wav_to_16k;

use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::voice_config::VoiceConfigDto;

// --- health ---------------------------------------------------------------

pub async fn health() -> impl IntoResponse {
    Json(json!({ "status": "ok" }))
}

pub async fn ready(State(st): State<AppState>) -> impl IntoResponse {
    match st.store.ping().await {
        Ok(_) => (
            StatusCode::OK,
            Json(json!({ "status": "ready", "db": "up" })),
        ),
        Err(e) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "status": "not_ready", "db": "down", "error": e.to_string() })),
        ),
    }
}

// --- simulated calls (WAV replay) -----------------------------------------

/// `POST /sim/calls` — upload a WAV, run it through the full pipeline once.
pub async fn sim_create(
    State(st): State<AppState>,
    mut multipart: Multipart,
) -> ApiResult<Json<serde_json::Value>> {
    let mut wav: Option<Vec<u8>> = None;
    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| ApiError::bad_request(e.to_string()))?
    {
        let is_file_field = field.name() == Some("file");
        let data = field
            .bytes()
            .await
            .map_err(|e| ApiError::bad_request(e.to_string()))?;
        // Prefer the explicit "file" field; otherwise accept the first part as
        // a fallback for ad-hoc clients (e.g. raw `curl --data-binary`).
        if is_file_field || wav.is_none() {
            wav = Some(data.to_vec());
        }
        if is_file_field {
            break;
        }
    }

    let wav = wav.ok_or_else(|| ApiError::bad_request("missing WAV file in multipart body"))?;
    let pcm = decode_wav_to_16k(&wav).map_err(|e| ApiError::bad_request(e.to_string()))?;

    let mut session =
        CallSession::begin(st.store.clone(), st.pipeline.clone(), CallMode::SimWav).await?;
    let call_id = session.call_id;
    st.emit(json!({ "type": "call_started", "call_id": call_id, "mode": "sim_wav" }));

    // Drain audio output while the turn runs.
    let (tx, mut rx) = mpsc::channel::<Vec<u8>>(1024);
    let collector = tokio::spawn(async move {
        let mut bytes = 0usize;
        while let Some(c) = rx.recv().await {
            bytes += c.len();
        }
        bytes
    });

    let result = session.handle_utterance(&pcm, tx).await;
    let audio_bytes = collector.await.unwrap_or(0);

    // Mark the call outcome based on whether the turn succeeded.
    let status = if result.is_ok() {
        CallStatus::Completed
    } else {
        CallStatus::Failed
    };
    let _ = session.end(status).await;

    let report = result?;
    st.emit(json!({
        "type": "turn_complete",
        "call_id": call_id,
        "first_audible_ms": report.first_audible_ms,
        "total_turn_ms": report.total_turn_ms,
    }));

    Ok(Json(json!({
        "call_id": call_id,
        "transcript": report.transcript,
        "response": report.response,
        "barged_in": report.barged_in,
        "audio_bytes": audio_bytes,
        "metrics": {
            "first_audible_ms": report.first_audible_ms,
            "total_turn_ms": report.total_turn_ms,
        },
    })))
}

// --- calls / turns / metrics ----------------------------------------------

pub async fn list_calls(State(st): State<AppState>) -> ApiResult<Json<serde_json::Value>> {
    let calls = st.store.list_calls(100).await?;
    Ok(Json(json!({ "calls": calls })))
}

pub async fn get_call(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    let call = st.store.get_call(id).await?;
    let turns = st.store.list_turns(id).await?;
    let metrics = st.store.list_metrics(id).await?;
    Ok(Json(
        json!({ "call": call, "turns": turns, "metrics": metrics }),
    ))
}

// --- settings -------------------------------------------------------------

pub async fn list_settings(State(st): State<AppState>) -> ApiResult<Json<serde_json::Value>> {
    let settings = st.store.list_settings().await?;
    Ok(Json(json!({ "settings": settings })))
}

pub async fn set_setting(
    State(st): State<AppState>,
    Path(key): Path<String>,
    Json(value): Json<serde_json::Value>,
) -> ApiResult<Json<serde_json::Value>> {
    st.store.set_setting(&key, &value).await?;
    Ok(Json(json!({ "key": key, "value": value })))
}

// --- ASR benchmarks -------------------------------------------------------

pub async fn list_benchmarks(State(st): State<AppState>) -> ApiResult<Json<serde_json::Value>> {
    let benchmarks = st.store.list_benchmarks().await?;
    Ok(Json(json!({ "benchmarks": benchmarks })))
}

// --- voice / locale config ------------------------------------------------

pub async fn get_voice_config(State(st): State<AppState>) -> ApiResult<Json<serde_json::Value>> {
    let cfg = st.voice_config.get().await;
    Ok(Json(json!({ "config": cfg })))
}

pub async fn put_voice_config(
    State(st): State<AppState>,
    Json(body): Json<VoiceConfigDto>,
) -> ApiResult<Json<serde_json::Value>> {
    let saved = st.voice_config.save(&st.store, body).await?;
    st.voice_config.sync_runtime(&st.pipeline).await;
    Ok(Json(json!({ "config": saved })))
}

// --- host resource stats --------------------------------------------------

pub async fn system_stats() -> impl IntoResponse {
    let stats = tokio::task::spawn_blocking(crate::system::current_stats)
        .await
        .unwrap_or_else(|_| crate::system::empty_stats());
    Json(stats)
}

// --- admin event stream (SSE) ---------------------------------------------

pub async fn admin_events(
    State(st): State<AppState>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let rx = st.events.subscribe();
    let stream = BroadcastStream::new(rx)
        .filter_map(|msg| async move { msg.ok().map(|data| Ok(Event::default().data(data))) });
    Sse::new(stream).keep_alive(KeepAlive::default())
}
