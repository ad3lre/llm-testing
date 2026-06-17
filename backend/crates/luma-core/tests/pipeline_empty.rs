use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use async_trait::async_trait;
use luma_core::pipeline::VoicePipeline;
use luma_llm::{LlmClient, LlmError, Message, TokenStream};
use luma_store::Store;
use luma_tts::{AudioStream, TtsClient, TtsError, VoiceConfig};
use luma_voice::{AsrError, SpeechRecognizer, Transcript};
use tokio::sync::mpsc;

struct NoopAsr;

#[async_trait]
impl SpeechRecognizer for NoopAsr {
    async fn transcribe_stream(
        &self,
        _frames: &[luma_voice::AudioFrame],
    ) -> Result<Transcript, AsrError> {
        panic!("should not be called")
    }

    async fn transcribe_utterance(&self, _pcm: &[i16]) -> Result<Transcript, AsrError> {
        panic!("should not be called")
    }

    fn name(&self) -> &'static str {
        "noop"
    }
}

struct NoopLlm;

#[async_trait]
impl LlmClient for NoopLlm {
    async fn stream_response(&self, _messages: &[Message]) -> Result<TokenStream, LlmError> {
        panic!("should not be called")
    }

    fn provider(&self) -> &'static str {
        "noop"
    }
}

struct NoopTts;

#[async_trait]
impl TtsClient for NoopTts {
    async fn synthesize(&self, _text: &str, _voice: &VoiceConfig) -> Result<AudioStream, TtsError> {
        panic!("should not be called")
    }

    fn name(&self) -> &'static str {
        "noop"
    }
}

#[tokio::test]
async fn empty_pcm_short_circuits_pipeline() {
    let pipeline = VoicePipeline {
        asr: Arc::new(NoopAsr),
        llm: Arc::new(NoopLlm),
        tts: Arc::new(NoopTts),
        store: Store::connect_lazy("postgres://luma:luma@127.0.0.1:1/nodb").expect("lazy pool"),
        system_prompt: "test".into(),
        voice: VoiceConfig::default(),
        runtime: None,
        context_turns: 0,
    };

    let (tx, _rx) = mpsc::channel(4);
    let report = pipeline
        .run_turn(
            uuid::Uuid::new_v4(),
            &[],
            tx,
            Arc::new(AtomicBool::new(false)),
            None,
        )
        .await
        .expect("run_turn");

    assert!(!report.barged_in);
    assert!(report.transcript.is_empty());
    assert!(report.response.is_empty());
}
