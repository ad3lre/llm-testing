//! Automatic speech recognition abstraction.
//!
//! Primary: Parakeet TDT. Benchmark candidates: Parakeet EOU, Voxtral API.
//! During macOS development, Parakeet runs behind an HTTP sidecar (`PARAKEET_URL`).

use async_trait::async_trait;

use crate::audio::AudioFrame;

#[derive(Debug, Clone, Default)]
pub struct Transcript {
    pub text: String,
    /// Whether this is a final result (vs. a partial/streaming hypothesis).
    pub is_final: bool,
    /// Optional model confidence in [0, 1].
    pub confidence: Option<f32>,
}

#[derive(Debug, thiserror::Error)]
pub enum AsrError {
    #[error("http error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("asr provider error: {0}")]
    Provider(String),
    #[error("not implemented: {0}")]
    NotImplemented(&'static str),
}

/// Recognizer abstraction. Streaming feeds partial hypotheses; utterance mode
/// transcribes a complete buffer at end-of-speech.
#[async_trait]
pub trait SpeechRecognizer: Send + Sync {
    /// Push frames incrementally; returns the latest (possibly partial) hypothesis.
    async fn transcribe_stream(&self, frames: &[AudioFrame]) -> Result<Transcript, AsrError>;

    /// Transcribe a complete utterance (16 kHz mono PCM).
    async fn transcribe_utterance(&self, pcm: &[i16]) -> Result<Transcript, AsrError>;

    fn name(&self) -> &'static str;
}

/// Parakeet TDT recognizer.
///
/// Talks to an HTTP sidecar that accepts raw 16 kHz PCM and returns a transcript.
/// Swap [`base_url`] for an in-process CUDA model in Phase 3 without changing callers.
#[derive(Clone)]
pub struct ParakeetAsr {
    http: reqwest::Client,
    base_url: String,
}

fn sidecar_http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(120))
        .build()
        .expect("http client")
}

impl ParakeetAsr {
    pub fn new(base_url: impl Into<String>) -> Self {
        Self {
            http: sidecar_http_client(),
            base_url: base_url.into(),
        }
    }

    pub fn from_env() -> Self {
        let base_url =
            std::env::var("PARAKEET_URL").unwrap_or_else(|_| "http://localhost:8002".into());
        Self::new(base_url)
    }

    fn pcm_to_bytes(pcm: &[i16]) -> Vec<u8> {
        let mut out = Vec::with_capacity(pcm.len() * 2);
        for &s in pcm {
            out.extend_from_slice(&s.to_le_bytes());
        }
        out
    }
}

#[async_trait]
impl SpeechRecognizer for ParakeetAsr {
    async fn transcribe_stream(&self, frames: &[AudioFrame]) -> Result<Transcript, AsrError> {
        let pcm: Vec<i16> = frames
            .iter()
            .flat_map(|f| f.samples.iter().copied())
            .collect();
        let mut t = self.transcribe_utterance(&pcm).await?;
        t.is_final = false;
        Ok(t)
    }

    async fn transcribe_utterance(&self, pcm: &[i16]) -> Result<Transcript, AsrError> {
        let body = Self::pcm_to_bytes(pcm);
        let resp = self
            .http
            .post(format!("{}/transcribe", self.base_url))
            .header("content-type", "application/octet-stream")
            .header("x-sample-rate", "16000")
            .body(body)
            .send()
            .await?
            .error_for_status()?;

        let v: serde_json::Value = resp.json().await?;
        Ok(Transcript {
            text: v["text"].as_str().unwrap_or_default().to_string(),
            is_final: true,
            confidence: v["confidence"].as_f64().map(|c| c as f32),
        })
    }

    fn name(&self) -> &'static str {
        "parakeet-tdt"
    }
}
