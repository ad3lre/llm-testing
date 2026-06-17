//! Telephony adapters.
//!
//! Phase 1 ships only the simulated audio source (WAV / live frames). Asterisk
//! ARI + Peoplefone (Phase 2) are stubbed behind the same [`AudioSource`] trait
//! so the voice pipeline never changes when real telephony is added.

pub mod asterisk;
pub mod sim;

pub use asterisk::AsteriskAri;
pub use sim::{decode_wav_to_16k, WavSource};

use luma_voice::AudioFrame;

#[derive(Debug, thiserror::Error)]
pub enum TelephonyError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("wav decode error: {0}")]
    Wav(String),
    #[error("ari error: {0}")]
    Ari(String),
    #[error("not implemented: {0}")]
    NotImplemented(&'static str),
}

/// A source of audio frames feeding the voice pipeline, regardless of origin
/// (WAV replay, live mic, or an Asterisk external-media stream).
pub trait AudioSource {
    /// Pull the next frame, or `None` when the source is exhausted.
    fn next_frame(&mut self) -> Option<AudioFrame>;
}
