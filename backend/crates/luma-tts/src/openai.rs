//! OpenAI TTS for local development (no Chatterbox sidecar).
//!
//! Returns 16 kHz mono PCM by requesting OpenAI's 24 kHz PCM output and
//! downsampling to match the rest of the voice pipeline.

use std::pin::Pin;

use async_trait::async_trait;
use bytes::Bytes;
use futures::{stream, Stream};
use serde_json::json;

use crate::{AudioStream, TtsClient, TtsError, VoiceConfig};

const OPENAI_PCM_RATE: u32 = 24_000;
const PIPELINE_RATE: u32 = 16_000;

/// OpenAI Audio Speech API client.
#[derive(Clone)]
pub struct OpenAiTts {
    http: reqwest::Client,
    api_key: String,
    base_url: String,
    model: String,
    voice: String,
}

impl OpenAiTts {
    pub fn new(
        api_key: impl Into<String>,
        base_url: impl Into<String>,
        model: impl Into<String>,
        voice: impl Into<String>,
    ) -> Self {
        Self {
            http: reqwest::Client::new(),
            api_key: api_key.into(),
            base_url: base_url.into(),
            model: model.into(),
            voice: voice.into(),
        }
    }

    pub fn from_env() -> Result<Self, TtsError> {
        let api_key = std::env::var("OPENAI_API_KEY")
            .map_err(|_| TtsError::Provider("OPENAI_API_KEY not set".into()))?;
        let base_url =
            std::env::var("OPENAI_BASE_URL").unwrap_or_else(|_| "https://api.openai.com/v1".into());
        let model = std::env::var("OPENAI_TTS_MODEL").unwrap_or_else(|_| "tts-1".into());
        let voice = std::env::var("OPENAI_TTS_VOICE").unwrap_or_else(|_| "nova".into());
        Ok(Self::new(api_key, base_url, model, voice))
    }

    fn bytes_to_i16(pcm: &[u8]) -> Vec<i16> {
        pcm.chunks_exact(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]))
            .collect()
    }

    fn resample_to_16k(input: &[i16], from_rate: u32) -> Vec<i16> {
        if from_rate == PIPELINE_RATE || input.is_empty() {
            return input.to_vec();
        }
        let ratio = PIPELINE_RATE as f64 / from_rate as f64;
        let out_len = ((input.len() as f64) * ratio).round() as usize;
        let mut out = Vec::with_capacity(out_len);
        for i in 0..out_len {
            let src = (i as f64 / ratio) as usize;
            out.push(input[src.min(input.len() - 1)]);
        }
        out
    }

    fn i16_to_bytes(samples: &[i16]) -> Vec<u8> {
        let mut out = Vec::with_capacity(samples.len() * 2);
        for &s in samples {
            out.extend_from_slice(&s.to_le_bytes());
        }
        out
    }
}

#[async_trait]
impl TtsClient for OpenAiTts {
    async fn synthesize(&self, text: &str, _voice: &VoiceConfig) -> Result<AudioStream, TtsError> {
        let body = json!({
            "model": self.model,
            "input": text,
            "voice": self.voice,
            "response_format": "pcm",
        });

        let pcm_bytes = self
            .http
            .post(format!("{}/audio/speech", self.base_url))
            .bearer_auth(&self.api_key)
            .json(&body)
            .send()
            .await?
            .error_for_status()?
            .bytes()
            .await?;

        let samples = Self::resample_to_16k(&Self::bytes_to_i16(&pcm_bytes), OPENAI_PCM_RATE);
        let audio = Self::i16_to_bytes(&samples);

        // Chunk so playback can begin before the full buffer is sent.
        const CHUNK: usize = 3200; // 100 ms at 16 kHz mono s16le
        let chunks: Vec<Result<Bytes, TtsError>> = audio
            .chunks(CHUNK)
            .map(|c| Ok(Bytes::copy_from_slice(c)))
            .collect();

        let stream: Pin<Box<dyn Stream<Item = Result<Bytes, TtsError>> + Send>> =
            Box::pin(stream::iter(chunks));
        Ok(stream)
    }

    fn name(&self) -> &'static str {
        "openai-tts"
    }
}
