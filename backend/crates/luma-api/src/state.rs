//! Shared application state and provider wiring.

use std::sync::Arc;

use tokio::sync::{broadcast, RwLock};

use luma_core::{RuntimeVoice, VoicePipeline};
use luma_llm::{AnthropicClient, GeminiClient, LlmClient, OpenAiClient, Provider};
use luma_store::Store;
use luma_tts::{ChatterboxClient, OpenAiTts, TtsClient};
use luma_voice::{OpenAiWhisperAsr, ParakeetAsr, SpeechRecognizer};

use crate::voice_config::{load_from_store, VoiceConfigDto, VoiceConfigState};
use crate::llm_perf::LlmPerfState;

#[derive(Clone)]
pub struct AppState {
    pub store: Store,
    pub pipeline: VoicePipeline,
    pub voice_config: VoiceConfigState,
    pub llm_perf: LlmPerfState,
    /// Admin event bus (serialized JSON lines) for the SSE stream.
    pub events: broadcast::Sender<String>,
}

impl AppState {
    pub async fn build(store: Store) -> Self {
        let dto = load_from_store(&store).await;
        let voice_config = VoiceConfigState::new(dto.clone());
        if let Err(e) = voice_config.push_sidecars_on_boot(&dto).await {
            tracing::warn!(error = %e, "could not push voice config to sidecars at boot");
        }

        let runtime = Arc::new(RwLock::new(RuntimeVoice {
            system_prompt: dto.system_prompt.clone(),
            voice: dto.to_voice_config(),
        }));

        let asr = build_asr();
        let tts = build_tts();
        let llm = build_llm();

        let context_turns = std::env::var("LLM_CONTEXT_TURNS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(4);

        let pipeline = VoicePipeline {
            asr,
            llm,
            tts,
            store: store.clone(),
            system_prompt: dto.system_prompt.clone(),
            voice: dto.to_voice_config(),
            runtime: Some(runtime),
            context_turns,
        };

        let (events, _) = broadcast::channel(256);
        Self {
            store,
            pipeline,
            voice_config,
            llm_perf: LlmPerfState::new(),
            events,
        }
    }

    pub fn emit(&self, event: serde_json::Value) {
        let _ = self.events.send(event.to_string());
    }
}

impl VoiceConfigState {
    pub async fn push_sidecars_on_boot(&self, dto: &VoiceConfigDto) -> anyhow::Result<()> {
        self.push_sidecars(dto).await
    }

    pub async fn save(&self, store: &Store, dto: VoiceConfigDto) -> anyhow::Result<VoiceConfigDto> {
        let applied = self.apply(dto).await?;
        store
            .set_setting(
                crate::voice_config::SETTING_KEY,
                &serde_json::to_value(&applied)?,
            )
            .await?;
        Ok(applied)
    }

    pub async fn sync_runtime(&self, pipeline: &VoicePipeline) {
        if let Some(rt) = &pipeline.runtime {
            let dto = self.get().await;
            let mut guard = rt.write().await;
            guard.system_prompt = dto.system_prompt.clone();
            guard.voice = dto.to_voice_config();
        }
    }
}

fn voice_provider() -> String {
    std::env::var("LUMA_VOICE_PROVIDER")
        .unwrap_or_else(|_| "sidecar".into())
        .to_lowercase()
}

fn build_asr() -> Arc<dyn SpeechRecognizer> {
    match voice_provider().as_str() {
        "openai" | "whisper" => match OpenAiWhisperAsr::from_env() {
            Ok(asr) => {
                tracing::info!("ASR: OpenAI Whisper");
                Arc::new(asr)
            }
            Err(e) => {
                tracing::warn!(error = %e, "OpenAI ASR unavailable, falling back to Parakeet sidecar");
                Arc::new(ParakeetAsr::from_env())
            }
        },
        _ => {
            tracing::info!("ASR: Parakeet sidecar");
            Arc::new(ParakeetAsr::from_env())
        }
    }
}

fn build_tts() -> Arc<dyn TtsClient> {
    match voice_provider().as_str() {
        "openai" => match OpenAiTts::from_env() {
            Ok(tts) => {
                tracing::info!("TTS: OpenAI");
                Arc::new(tts)
            }
            Err(e) => {
                tracing::warn!(error = %e, "OpenAI TTS unavailable, falling back to Chatterbox sidecar");
                Arc::new(ChatterboxClient::from_env())
            }
        },
        _ => {
            let sr = std::env::var("TTS_SAMPLE_RATE").unwrap_or_else(|_| "24000".into());
            tracing::info!(sample_rate = %sr, "TTS: Chatterbox sidecar");
            Arc::new(ChatterboxClient::from_env())
        }
    }
}

fn build_llm() -> Arc<dyn LlmClient> {
    let provider = std::env::var("LLM_PROVIDER").unwrap_or_else(|_| "ollama".into());
    match Provider::parse(&provider).unwrap_or(Provider::OpenAi) {
        Provider::OpenAi => {
            let base_url = std::env::var("OPENAI_BASE_URL")
                .unwrap_or_else(|_| "http://localhost:11434/v1".into());
            let is_local = base_url.contains("localhost") || base_url.contains("127.0.0.1");
            let api_key = std::env::var("OPENAI_API_KEY").unwrap_or_else(|_| {
                if is_local {
                    "ollama".into()
                } else {
                    String::new()
                }
            });
            let model = std::env::var("OPENAI_MODEL").unwrap_or_else(|_| {
                if is_local {
                    "llama3.2:3b".into()
                } else {
                    "gpt-5".into()
                }
            });
            if is_local {
                tracing::info!(model = %model, %base_url, "LLM: Ollama (local)");
            }
            Arc::new(OpenAiClient::new(api_key, model, base_url))
        }
        Provider::Anthropic => Arc::new(AnthropicClient::new(
            std::env::var("ANTHROPIC_API_KEY").unwrap_or_default(),
            std::env::var("ANTHROPIC_MODEL").unwrap_or_else(|_| "claude-sonnet-4-5".into()),
        )),
        Provider::Gemini => Arc::new(GeminiClient::new(
            std::env::var("GEMINI_API_KEY").unwrap_or_default(),
            std::env::var("GEMINI_MODEL").unwrap_or_else(|_| "gemini-2.5-pro".into()),
        )),
    }
}
