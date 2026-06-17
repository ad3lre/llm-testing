//! Database row models and the enums that back the `TEXT` discriminator columns.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

/// How a call entered the system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CallMode {
    /// Pre-recorded WAV replayed through the pipeline.
    SimWav,
    /// Live microphone stream over a WebSocket.
    SimLive,
    /// Real telephony via Asterisk (Phase 2).
    Telephony,
    /// Text chat in the web UI.
    TextChat,
}

impl CallMode {
    pub fn as_str(self) -> &'static str {
        match self {
            CallMode::SimWav => "sim_wav",
            CallMode::SimLive => "sim_live",
            CallMode::Telephony => "telephony",
            CallMode::TextChat => "text_chat",
        }
    }
}

/// Lifecycle status of a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CallStatus {
    Active,
    Completed,
    Failed,
}

impl CallStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            CallStatus::Active => "active",
            CallStatus::Completed => "completed",
            CallStatus::Failed => "failed",
        }
    }
}

/// Speaker for a conversational turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnRole {
    User,
    Assistant,
    System,
}

impl TurnRole {
    pub fn as_str(self) -> &'static str {
        match self {
            TurnRole::User => "user",
            TurnRole::Assistant => "assistant",
            TurnRole::System => "system",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct Call {
    pub id: Uuid,
    pub mode: String,
    pub status: String,
    pub started_at: DateTime<Utc>,
    pub ended_at: Option<DateTime<Utc>>,
    pub title: Option<String>,
    pub model: Option<String>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct Turn {
    pub id: Uuid,
    pub call_id: Uuid,
    pub role: String,
    pub text: String,
    pub audio_ref: Option<String>,
    pub latency_ms: Option<i32>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct Setting {
    pub key: String,
    pub value_json: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct AsrBenchmark {
    pub id: Uuid,
    pub provider: String,
    pub wav_hash: String,
    pub transcript: String,
    pub wer: Option<f64>,
    pub latency_ms: Option<i32>,
    pub created_at: DateTime<Utc>,
}

/// Per-turn latency breakdown. All stage values are milliseconds from speech end.
#[derive(Debug, Clone, Default, Serialize, Deserialize, FromRow)]
pub struct CallMetrics {
    pub id: Uuid,
    pub call_id: Uuid,
    pub turn_id: Option<Uuid>,
    pub vad_end_ms: Option<i32>,
    pub asr_complete_ms: Option<i32>,
    pub llm_first_token_ms: Option<i32>,
    pub tts_first_chunk_ms: Option<i32>,
    pub playback_start_ms: Option<i32>,
    pub total_turn_ms: Option<i32>,
    pub created_at: DateTime<Utc>,
}

/// Latency values to persist for a turn (without the generated columns).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NewCallMetrics {
    pub call_id: Uuid,
    pub turn_id: Option<Uuid>,
    pub vad_end_ms: Option<i32>,
    pub asr_complete_ms: Option<i32>,
    pub llm_first_token_ms: Option<i32>,
    pub tts_first_chunk_ms: Option<i32>,
    pub playback_start_ms: Option<i32>,
    pub total_turn_ms: Option<i32>,
}

#[cfg(test)]
mod tests {
    use super::{CallMode, CallStatus, TurnRole};

    #[test]
    fn discriminators_match_schema_strings() {
        assert_eq!(CallMode::SimWav.as_str(), "sim_wav");
        assert_eq!(CallMode::SimLive.as_str(), "sim_live");
        assert_eq!(CallMode::Telephony.as_str(), "telephony");
        assert_eq!(CallMode::TextChat.as_str(), "text_chat");
        assert_eq!(CallStatus::Active.as_str(), "active");
        assert_eq!(CallStatus::Completed.as_str(), "completed");
        assert_eq!(CallStatus::Failed.as_str(), "failed");
        assert_eq!(TurnRole::User.as_str(), "user");
        assert_eq!(TurnRole::Assistant.as_str(), "assistant");
        assert_eq!(TurnRole::System.as_str(), "system");
    }
}
