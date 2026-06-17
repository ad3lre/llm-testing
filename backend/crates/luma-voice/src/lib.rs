//! Voice front-end: audio framing, Silero VAD, and Parakeet ASR abstractions.
//!
//! On macOS during early development, ASR/TTS run behind HTTP sidecars while
//! Silero VAD runs in-process (pure Rust, bundled weights).
//! and measured. The trait surfaces are stable; only the implementations change
//! when CUDA/native models land in Phase 3.

pub mod asr;
pub mod audio;
pub mod openai_asr;
pub mod vad;

pub use asr::{AsrError, ParakeetAsr, SpeechRecognizer, Transcript};
pub use openai_asr::OpenAiWhisperAsr;
pub use audio::AudioFrame;
pub use vad::{SileroVad, Vad, VadConfig, VadEvent};
