//! Text-to-speech abstraction (Chatterbox sidecar or OpenAI for development).
//!
//! Deployment: `Rust → HTTP → Chatterbox sidecar`. Audio is streamed back in
//! chunks so playback can begin on the first chunk (TTS first-chunk target
//! < 200 ms). Barge-in cancels the stream by dropping it.

mod openai;

use std::pin::Pin;

use async_trait::async_trait;
use bytes::Bytes;
use futures::{Stream, StreamExt};
use serde_json::json;

/// A stream of raw audio chunks (PCM/encoded as produced by the sidecar).
pub type AudioStream = Pin<Box<dyn Stream<Item = Result<Bytes, TtsError>> + Send>>;

#[derive(Debug, thiserror::Error)]
pub enum TtsError {
    #[error("http error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("tts provider error: {0}")]
    Provider(String),
}

/// Voice selection / cloning configuration.
#[derive(Debug, Clone)]
pub struct VoiceConfig {
    /// Named voice known to the sidecar.
    pub voice: String,
    /// Optional path to a local reference WAV for voice cloning.
    pub reference_wav: Option<String>,
    /// TTS language code (e.g. `de`, `en`) for multilingual engines.
    pub language: String,
}

impl Default for VoiceConfig {
    fn default() -> Self {
        Self {
            voice: "default".into(),
            reference_wav: None,
            language: "de".into(),
        }
    }
}

#[async_trait]
pub trait TtsClient: Send + Sync {
    /// Synthesize `text` and stream audio chunks as they are produced.
    async fn synthesize(&self, text: &str, voice: &VoiceConfig) -> Result<AudioStream, TtsError>;

    fn name(&self) -> &'static str;
}

/// Chatterbox-Turbo client.
#[derive(Clone)]
pub struct ChatterboxClient {
    http: reqwest::Client,
    base_url: String,
}

fn sidecar_http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(120))
        .build()
        .expect("http client")
}

impl ChatterboxClient {
    pub fn new(base_url: impl Into<String>) -> Self {
        Self {
            http: sidecar_http_client(),
            base_url: base_url.into(),
        }
    }

    pub fn from_env() -> Self {
        let base_url =
            std::env::var("CHATTERBOX_URL").unwrap_or_else(|_| "http://localhost:8001".into());
        Self::new(base_url)
    }
}

#[async_trait]
impl TtsClient for ChatterboxClient {
    async fn synthesize(&self, text: &str, voice: &VoiceConfig) -> Result<AudioStream, TtsError> {
        let sample_rate = std::env::var("TTS_SAMPLE_RATE")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(24_000);

        let body = json!({
            "text": text,
            "voice": voice.voice,
            "reference_wav": voice.reference_wav,
            "language": voice.language,
            "stream": true,
            "format": "pcm_s16le",
            "sample_rate": sample_rate,
        });

        let resp = self
            .http
            .post(format!("{}/synthesize", self.base_url))
            .json(&body)
            .send()
            .await?
            .error_for_status()?;

        let mut bytes = resp.bytes_stream();
        let stream = async_stream::try_stream! {
            while let Some(chunk) = bytes.next().await {
                yield chunk?;
            }
        };

        Ok(Box::pin(stream))
    }

    fn name(&self) -> &'static str {
        "chatterbox-turbo"
    }
}

pub use openai::OpenAiTts;
