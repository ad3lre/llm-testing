//! Luma core: call state machine, voice orchestration, session lifecycle, and
//! latency tracking. This crate ties together `luma-voice`, `luma-llm`,
//! `luma-tts`, `luma-tools`, and `luma-store` without depending on the web/API
//! layer.

pub mod cancel;
pub mod metrics;
pub mod pipeline;
pub mod session;
pub mod state;

pub use metrics::{targets, LatencyTracker};
pub use pipeline::{LatencySnapshot, PipelineError, RuntimeVoice, TurnReport, VoicePipeline};
pub use session::{BargeHandle, CallSession, SessionError};
pub use state::{InvalidTransition, VoiceEvent, VoiceState};
