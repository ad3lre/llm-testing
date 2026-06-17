//! Live LLM performance metrics — measured from real Ollama timings, cleared when idle.

use std::sync::{Arc, RwLock};
use std::time::Instant;

use chrono::Utc;
use serde::Serialize;

use crate::ollama_stream::OllamaDoneStats;

#[derive(Debug, Clone, Serialize)]
pub struct LlmPerfSnapshot {
    pub status: String,
    pub model: Option<String>,
    pub first_token_ms: Option<i32>,
    pub tokens_out: u32,
    pub prompt_tokens: Option<u32>,
    pub tokens_per_sec: Option<f64>,
    pub total_ms: Option<i32>,
    pub sampled_at: String,
}

impl Default for LlmPerfSnapshot {
    fn default() -> Self {
        idle_snapshot()
    }
}

pub fn idle_snapshot() -> LlmPerfSnapshot {
    LlmPerfSnapshot {
        status: "idle".into(),
        model: None,
        first_token_ms: None,
        tokens_out: 0,
        prompt_tokens: None,
        tokens_per_sec: None,
        total_ms: None,
        sampled_at: Utc::now().to_rfc3339(),
    }
}

pub struct StreamTracker {
    pub started: Instant,
    pub first_token: Option<Instant>,
    pub chunk_count: u32,
}

#[derive(Clone)]
pub struct LlmPerfState {
    snap: Arc<RwLock<LlmPerfSnapshot>>,
}

impl LlmPerfState {
    pub fn new() -> Self {
        Self {
            snap: Arc::new(RwLock::new(idle_snapshot())),
        }
    }

    pub fn get(&self) -> LlmPerfSnapshot {
        self.snap.read().map(|s| s.clone()).unwrap_or_else(|_| idle_snapshot())
    }

    pub fn begin(&self, model: &str) {
        if let Ok(mut s) = self.snap.write() {
            s.status = "generating".into();
            s.model = Some(model.to_string());
            s.first_token_ms = None;
            s.tokens_out = 0;
            s.prompt_tokens = None;
            s.tokens_per_sec = None;
            s.total_ms = Some(0);
            s.sampled_at = Utc::now().to_rfc3339();
        }
    }

    pub fn on_delta(&self, model: &str, tracker: &mut StreamTracker) {
        let now = Instant::now();
        if tracker.first_token.is_none() {
            tracker.first_token = Some(now);
        }
        tracker.chunk_count += 1;

        let first_ms = (tracker.first_token.unwrap().duration_since(tracker.started).as_millis() as i32)
            .max(0);
        let elapsed_gen_ms = now
            .duration_since(tracker.first_token.unwrap())
            .as_millis() as f64;
        let total_ms = (now.duration_since(tracker.started).as_millis() as i32).max(0);

        let tokens_per_sec = if elapsed_gen_ms > 0.0 {
            tracker.chunk_count as f64 / (elapsed_gen_ms / 1000.0)
        } else {
            0.0
        };

        if let Ok(mut s) = self.snap.write() {
            s.status = "generating".into();
            s.model = Some(model.to_string());
            s.tokens_out = tracker.chunk_count;
            s.first_token_ms = Some(first_ms);
            s.tokens_per_sec = Some(tokens_per_sec);
            s.total_ms = Some(total_ms);
            s.sampled_at = Utc::now().to_rfc3339();
        }
    }

    pub fn finish_idle(&self) {
        if let Ok(mut s) = self.snap.write() {
            *s = idle_snapshot();
        }
    }

    pub fn metrics_from_ollama(
        model: &str,
        tracker: &StreamTracker,
        done: &OllamaDoneStats,
    ) -> serde_json::Value {
        let first_ms = tracker
            .first_token
            .map(|t| (t.duration_since(tracker.started).as_millis() as i32).max(0));

        let total_ms = if done.total_duration_ns > 0 {
            (done.total_duration_ns / 1_000_000) as i32
        } else {
            0
        };

        let tokens_per_sec = if done.eval_duration_ns > 0 && done.eval_count > 0 {
            done.eval_count as f64 / (done.eval_duration_ns as f64 / 1e9)
        } else {
            0.0
        };

        serde_json::json!({
            "model": model,
            "first_token_ms": first_ms,
            "tokens_out": done.eval_count,
            "prompt_tokens": done.prompt_eval_count,
            "tokens_per_sec": tokens_per_sec,
            "total_ms": total_ms,
        })
    }

    pub fn metrics_from_tracker(model: &str, tracker: &StreamTracker) -> serde_json::Value {
        let first_ms = tracker
            .first_token
            .map(|t| (t.duration_since(tracker.started).as_millis() as i32).max(0));
        let total_ms = (tracker.started.elapsed().as_millis() as i32).max(0);
        let tokens_per_sec = if let Some(ft) = tracker.first_token {
            let gen_ms = tracker.started.elapsed().as_millis().saturating_sub(
                ft.duration_since(tracker.started).as_millis(),
            ) as f64;
            if gen_ms > 0.0 {
                tracker.chunk_count as f64 / (gen_ms / 1000.0)
            } else {
                0.0
            }
        } else {
            0.0
        };

        serde_json::json!({
            "model": model,
            "first_token_ms": first_ms,
            "tokens_out": tracker.chunk_count,
            "prompt_tokens": null,
            "tokens_per_sec": tokens_per_sec,
            "total_ms": total_ms,
        })
    }
}
