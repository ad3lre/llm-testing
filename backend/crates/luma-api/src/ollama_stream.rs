//! Ollama native `/api/chat` streaming with real token counts from the final chunk.

use std::pin::Pin;
use std::time::Duration;

use futures::{Stream, StreamExt};
use luma_llm::{LlmError, Message, Role};
use serde_json::{json, Value};

pub struct OllamaDoneStats {
    pub eval_count: u32,
    pub prompt_eval_count: u32,
    pub eval_duration_ns: u64,
    pub total_duration_ns: u64,
    pub prompt_eval_duration_ns: u64,
}

pub enum OllamaChunk {
    Delta(String),
    Done(OllamaDoneStats),
}

pub fn ollama_tags_url(base_url_v1: &str) -> String {
    base_url_v1.replace("/v1", "/api/tags")
}

pub fn ollama_chat_url(base_url_v1: &str) -> String {
    base_url_v1.replace("/v1", "/api/chat")
}

pub fn is_ollama_local(base_url_v1: &str) -> bool {
    let lower = base_url_v1.to_lowercase();
    lower.contains("11434") || lower.contains("ollama")
}

fn ollama_api_root(base_url_v1: &str) -> String {
    base_url_v1.replace("/v1", "")
}

/// Unload every loaded model except `keep` (frees VRAM for one-model-at-a-time use).
pub async fn prepare_only_model(base_url_v1: &str, keep: &str) -> Result<(), LlmError> {
    if !is_ollama_local(base_url_v1) {
        return Ok(());
    }
    let http = reqwest::Client::new();
    let ps_url = format!("{}/api/ps", ollama_api_root(base_url_v1));
    let resp = http
        .get(&ps_url)
        .timeout(Duration::from_secs(30))
        .send()
        .await?;
    if !resp.status().is_success() {
        return Ok(());
    }
    let body = resp.json::<Value>().await.unwrap_or(json!({}));
    let models = body["models"].as_array().cloned().unwrap_or_default();
    for m in models {
        let name = m["name"].as_str().unwrap_or("");
        if name.is_empty() || name == keep {
            continue;
        }
        unload_model(&http, base_url_v1, name).await;
        tracing::info!(unloaded = name, keep = keep, "released ollama model from VRAM");
    }
    Ok(())
}

async fn unload_model(http: &reqwest::Client, base_url_v1: &str, model: &str) {
    let url = format!("{}/api/generate", ollama_api_root(base_url_v1));
    let body = json!({ "model": model, "keep_alive": 0 });
    if let Err(e) = http
        .post(&url)
        .json(&body)
        .timeout(Duration::from_secs(60))
        .send()
        .await
    {
        tracing::warn!(model = model, error = %e, "ollama unload request failed");
    }
}

pub async fn stream_chat(
    base_url_v1: &str,
    model: &str,
    messages: &[Message],
) -> Result<Pin<Box<dyn Stream<Item = Result<OllamaChunk, LlmError>> + Send>>, LlmError> {
    let http = reqwest::Client::new();
    let ollama_messages: Vec<Value> = messages
        .iter()
        .filter(|m| m.role != Role::System)
        .map(|m| json!({ "role": m.role.as_str(), "content": m.content }))
        .collect();

    let system = messages
        .iter()
        .find(|m| m.role == Role::System)
        .map(|m| m.content.clone());

    let mut body = json!({
        "model": model,
        "stream": true,
        "messages": ollama_messages,
    });
    if let Some(sys) = system {
        body["system"] = json!(sys);
    }

    let resp = http
        .post(ollama_chat_url(base_url_v1))
        .json(&body)
        .timeout(Duration::from_secs(600))
        .send()
        .await?
        .error_for_status()?;

    let bytes = resp.bytes_stream();

    let stream = async_stream::try_stream! {
        let mut buf = String::new();
        let mut chunks = bytes;
        while let Some(chunk) = chunks.next().await {
            let chunk = chunk?;
            buf.push_str(&String::from_utf8_lossy(&chunk));
            while let Some(pos) = buf.find('\n') {
                let line: String = buf.drain(..=pos).collect();
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                let v: Value = serde_json::from_str(line)
                    .map_err(|e| LlmError::Provider(format!("ollama json: {e}")))?;

                if let Some(content) = v["message"]["content"].as_str() {
                    if !content.is_empty() {
                        yield OllamaChunk::Delta(content.to_string());
                    }
                }

                if v["done"].as_bool() == Some(true) {
                    let stats = OllamaDoneStats {
                        eval_count: v["eval_count"].as_u64().unwrap_or(0) as u32,
                        prompt_eval_count: v["prompt_eval_count"].as_u64().unwrap_or(0) as u32,
                        eval_duration_ns: v["eval_duration"].as_u64().unwrap_or(0),
                        total_duration_ns: v["total_duration"].as_u64().unwrap_or(0),
                        prompt_eval_duration_ns: v["prompt_eval_duration"].as_u64().unwrap_or(0),
                    };
                    yield OllamaChunk::Done(stats);
                }
            }
        }
    };

    Ok(Box::pin(stream))
}
