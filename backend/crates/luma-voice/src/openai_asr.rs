//! OpenAI Whisper transcription for local development (no Parakeet sidecar).

use std::io::Cursor;

use async_trait::async_trait;
use hound::{SampleFormat, WavSpec, WavWriter};

use crate::asr::{AsrError, SpeechRecognizer, Transcript};
use crate::audio::AudioFrame;

const SAMPLE_RATE: u32 = 16_000;

/// Whisper via the OpenAI Audio Transcriptions API.
#[derive(Clone)]
pub struct OpenAiWhisperAsr {
    http: reqwest::Client,
    api_key: String,
    base_url: String,
    model: String,
}

impl OpenAiWhisperAsr {
    pub fn new(api_key: impl Into<String>, base_url: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            http: reqwest::Client::new(),
            api_key: api_key.into(),
            base_url: base_url.into(),
            model: model.into(),
        }
    }

    pub fn from_env() -> Result<Self, AsrError> {
        let api_key =
            std::env::var("OPENAI_API_KEY").map_err(|_| AsrError::Provider("OPENAI_API_KEY not set".into()))?;
        let base_url =
            std::env::var("OPENAI_BASE_URL").unwrap_or_else(|_| "https://api.openai.com/v1".into());
        let model = std::env::var("OPENAI_WHISPER_MODEL").unwrap_or_else(|_| "whisper-1".into());
        Ok(Self::new(api_key, base_url, model))
    }

    fn pcm_to_wav(pcm: &[i16]) -> Result<Vec<u8>, AsrError> {
        let mut buf = Vec::new();
        {
            let spec = WavSpec {
                channels: 1,
                sample_rate: SAMPLE_RATE,
                bits_per_sample: 16,
                sample_format: SampleFormat::Int,
            };
            let mut writer = WavWriter::new(Cursor::new(&mut buf), spec)
                .map_err(|e| AsrError::Provider(e.to_string()))?;
            for &sample in pcm {
                writer
                    .write_sample(sample)
                    .map_err(|e| AsrError::Provider(e.to_string()))?;
            }
            writer
                .finalize()
                .map_err(|e| AsrError::Provider(e.to_string()))?;
        }
        Ok(buf)
    }
}

#[async_trait]
impl SpeechRecognizer for OpenAiWhisperAsr {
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
        if pcm.is_empty() {
            return Ok(Transcript {
                text: String::new(),
                is_final: true,
                confidence: None,
            });
        }

        let wav = Self::pcm_to_wav(pcm)?;
        let part = reqwest::multipart::Part::bytes(wav)
            .file_name("utterance.wav")
            .mime_str("audio/wav")
            .map_err(|e| AsrError::Provider(e.to_string()))?;

        let form = reqwest::multipart::Form::new()
            .part("file", part)
            .text("model", self.model.clone());

        let v: serde_json::Value = self
            .http
            .post(format!("{}/audio/transcriptions", self.base_url))
            .bearer_auth(&self.api_key)
            .multipart(form)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;

        Ok(Transcript {
            text: v["text"].as_str().unwrap_or_default().trim().to_string(),
            is_final: true,
            confidence: None,
        })
    }

    fn name(&self) -> &'static str {
        "openai-whisper"
    }
}
