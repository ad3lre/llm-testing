//! Per-turn latency tracking.
//!
//! Stage timings are captured relative to speech end (the moment the user stops
//! talking), matching the metrics pipeline in the design:
//!
//! ```text
//! Speech End → ASR Complete → LLM First Token → TTS First Chunk → Playback Start
//! ```

use std::time::Instant;

use luma_store::NewCallMetrics;
use uuid::Uuid;

/// Latency targets (milliseconds) used for dashboards/alerts.
pub mod targets {
    pub const VAD_END_MS: i32 = 200;
    pub const ASR_COMPLETE_MS: i32 = 300;
    pub const LLM_FIRST_TOKEN_MS: i32 = 500;
    pub const TTS_FIRST_CHUNK_MS: i32 = 200;
    pub const FIRST_AUDIBLE_MS: i32 = 1000;
    pub const LONG_TERM_GOAL_MS: i32 = 600;
}

/// Captures wall-clock offsets for a single turn.
#[derive(Debug, Clone)]
pub struct LatencyTracker {
    call_id: Uuid,
    turn_id: Option<Uuid>,
    /// Reference instant = speech end.
    speech_end: Instant,
    vad_end_ms: Option<i32>,
    asr_complete_ms: Option<i32>,
    llm_first_token_ms: Option<i32>,
    tts_first_chunk_ms: Option<i32>,
    playback_start_ms: Option<i32>,
}

impl LatencyTracker {
    /// Start a turn at end-of-speech.
    pub fn start(call_id: Uuid) -> Self {
        Self {
            call_id,
            turn_id: None,
            speech_end: Instant::now(),
            vad_end_ms: Some(0),
            asr_complete_ms: None,
            llm_first_token_ms: None,
            tts_first_chunk_ms: None,
            playback_start_ms: None,
        }
    }

    fn elapsed_ms(&self) -> i32 {
        self.speech_end.elapsed().as_millis() as i32
    }

    pub fn set_turn_id(&mut self, turn_id: Uuid) {
        self.turn_id = Some(turn_id);
    }

    pub fn mark_asr_complete(&mut self) {
        self.asr_complete_ms = Some(self.elapsed_ms());
    }

    pub fn mark_llm_first_token(&mut self) {
        if self.llm_first_token_ms.is_none() {
            self.llm_first_token_ms = Some(self.elapsed_ms());
        }
    }

    pub fn mark_tts_first_chunk(&mut self) {
        if self.tts_first_chunk_ms.is_none() {
            self.tts_first_chunk_ms = Some(self.elapsed_ms());
        }
    }

    pub fn mark_playback_start(&mut self) {
        if self.playback_start_ms.is_none() {
            self.playback_start_ms = Some(self.elapsed_ms());
        }
    }

    /// First audible response = playback start offset.
    pub fn first_audible_ms(&self) -> Option<i32> {
        self.playback_start_ms
    }

    pub fn asr_complete_ms(&self) -> Option<i32> {
        self.asr_complete_ms
    }

    pub fn llm_first_token_ms(&self) -> Option<i32> {
        self.llm_first_token_ms
    }

    pub fn tts_first_chunk_ms(&self) -> Option<i32> {
        self.tts_first_chunk_ms
    }

    pub fn playback_start_ms(&self) -> Option<i32> {
        self.playback_start_ms
    }

    /// Build the persistable record (total = current elapsed).
    pub fn finish(&self) -> NewCallMetrics {
        NewCallMetrics {
            call_id: self.call_id,
            turn_id: self.turn_id,
            vad_end_ms: self.vad_end_ms,
            asr_complete_ms: self.asr_complete_ms,
            llm_first_token_ms: self.llm_first_token_ms,
            tts_first_chunk_ms: self.tts_first_chunk_ms,
            playback_start_ms: self.playback_start_ms,
            total_turn_ms: Some(self.elapsed_ms()),
        }
    }
}
