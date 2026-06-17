//! Runtime voice/locale settings (persisted + pushed to sidecars).

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

use luma_tts::VoiceConfig;

pub const SETTING_KEY: &str = "voice_config";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VoiceConfigDto {
    pub locale: String,
    pub asr_language: String,
    pub tts_engine: String,
    pub tts_language: String,
    pub system_prompt: String,
    pub reference_wav: Option<String>,
    pub temperature: f32,
    pub top_p: f32,
    pub repetition_penalty: f32,
    pub cfg_weight: f32,
    pub exaggeration: f32,
}

impl Default for VoiceConfigDto {
    fn default() -> Self {
        Self::german()
    }
}

impl VoiceConfigDto {
    pub fn german() -> Self {
        Self {
            locale: "de".into(),
            asr_language: "de".into(),
            tts_engine: "multilingual".into(),
            tts_language: "de".into(),
            system_prompt: "Du bist Luma, ein warmer, natürlicher Telefonassistent. \
                Antworte auf Deutsch, kurz und gesprächsnah — maximal ein bis zwei Sätze. \
                Schreibe für gesprochene Sprache: einfache Wörter, keine Abkürzungen, \
                keine Aufzählungen, Zahlen ausschreiben. Klinge menschlich und ruhig, \
                nicht wie ein Roboter."
                .into(),
            reference_wav: None,
            temperature: 0.78,
            top_p: 0.92,
            repetition_penalty: 1.75,
            cfg_weight: 0.35,
            exaggeration: 0.35,
        }
    }

    pub fn english() -> Self {
        Self {
            locale: "en".into(),
            asr_language: "en".into(),
            tts_engine: "turbo".into(),
            tts_language: "en".into(),
            system_prompt: "You are Luma, a warm, natural phone assistant. Keep replies short \
                and conversational — one or two sentences. Write for speech: plain words, no \
                bullet lists, spell out numbers. Sound calm and human, not robotic."
                .into(),
            reference_wav: None,
            temperature: 0.72,
            top_p: 0.90,
            repetition_penalty: 1.15,
            cfg_weight: 0.0,
            exaggeration: 0.0,
        }
    }

    pub fn to_voice_config(&self) -> VoiceConfig {
        VoiceConfig {
            voice: "default".into(),
            reference_wav: self.reference_wav.clone().filter(|s| !s.is_empty()),
            language: self.tts_language.clone(),
        }
    }
}

#[derive(Clone)]
pub struct VoiceConfigState {
    inner: Arc<RwLock<VoiceConfigDto>>,
    asr_url: String,
    tts_url: String,
    http: reqwest::Client,
}

impl VoiceConfigState {
    pub fn new(dto: VoiceConfigDto) -> Self {
        let asr_url =
            std::env::var("PARAKEET_URL").unwrap_or_else(|_| "http://localhost:8002".into());
        let tts_url =
            std::env::var("CHATTERBOX_URL").unwrap_or_else(|_| "http://localhost:8001".into());
        Self {
            inner: Arc::new(RwLock::new(dto)),
            asr_url,
            tts_url,
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(10))
                .build()
                .expect("http client"),
        }
    }

    pub fn handle(&self) -> Arc<RwLock<VoiceConfigDto>> {
        self.inner.clone()
    }

    pub async fn get(&self) -> VoiceConfigDto {
        self.inner.read().await.clone()
    }

    pub async fn apply(&self, dto: VoiceConfigDto) -> anyhow::Result<VoiceConfigDto> {
        self.push_sidecars(&dto).await?;
        *self.inner.write().await = dto.clone();
        Ok(dto)
    }

    pub async fn push_sidecars(&self, dto: &VoiceConfigDto) -> anyhow::Result<()> {
        let asr_body = serde_json::json!({
            "language": dto.asr_language,
        });
        self.http
            .post(format!("{}/config", self.asr_url))
            .json(&asr_body)
            .send()
            .await?
            .error_for_status()?;

        let tts_body = serde_json::json!({
            "engine": dto.tts_engine,
            "language": dto.tts_language,
            "temperature": dto.temperature,
            "top_p": dto.top_p,
            "repetition_penalty": dto.repetition_penalty,
            "cfg_weight": dto.cfg_weight,
            "exaggeration": dto.exaggeration,
            "reference_wav": dto.reference_wav,
        });
        self.http
            .post(format!("{}/config", self.tts_url))
            .json(&tts_body)
            .send()
            .await?
            .error_for_status()?;
        Ok(())
    }
}

pub async fn load_from_store(store: &luma_store::Store) -> VoiceConfigDto {
    match store.get_setting(SETTING_KEY).await {
        Ok(Some(value)) => serde_json::from_value(value).unwrap_or_default(),
        _ => {
            let fallback = std::env::var("LLM_SYSTEM_PROMPT")
                .ok()
                .filter(|s| !s.is_empty())
                .map(|prompt| {
                    let mut dto = VoiceConfigDto::default();
                    dto.system_prompt = prompt;
                    dto
                })
                .unwrap_or_default();
            fallback
        }
    }
}
