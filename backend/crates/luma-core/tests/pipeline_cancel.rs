//! Pipeline cancellation tests with mock ASR/LLM/TTS (no database).

use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use futures::{stream, Stream};
use luma_core::pipeline::VoicePipeline;
use luma_llm::{LlmClient, LlmError, Message, TokenStream};
use luma_store::Store;
use luma_tts::{AudioStream, TtsClient, TtsError, VoiceConfig};
use luma_voice::{AsrError, SpeechRecognizer, Transcript};
use tokio::sync::mpsc;

struct SlowAsr;

#[async_trait]
impl SpeechRecognizer for SlowAsr {
    async fn transcribe_stream(
        &self,
        _frames: &[luma_voice::AudioFrame],
    ) -> Result<Transcript, AsrError> {
        Err(AsrError::NotImplemented("test"))
    }

    async fn transcribe_utterance(&self, _pcm: &[i16]) -> Result<Transcript, AsrError> {
        tokio::time::sleep(Duration::from_millis(200)).await;
        Ok(Transcript {
            text: "hello".into(),
            is_final: true,
            confidence: None,
        })
    }

    fn name(&self) -> &'static str {
        "slow-mock"
    }
}

struct TokenLlm;

#[async_trait]
impl LlmClient for TokenLlm {
    async fn stream_response(&self, _messages: &[Message]) -> Result<TokenStream, LlmError> {
        let s = stream::iter(vec![
            Ok("Hi. ".to_string()),
            Ok("There.".to_string()),
        ]);
        Ok(Box::pin(s))
    }

    fn provider(&self) -> &'static str {
        "mock"
    }
}

struct ChunkTts;

#[async_trait]
impl TtsClient for ChunkTts {
    async fn synthesize(&self, _text: &str, _voice: &VoiceConfig) -> Result<AudioStream, TtsError> {
        let pcm = vec![0u8; 320];
        let s: Pin<Box<dyn Stream<Item = Result<Bytes, TtsError>> + Send>> =
            Box::pin(stream::once(async move { Ok(Bytes::from(pcm)) }));
        Ok(s)
    }

    fn name(&self) -> &'static str {
        "mock"
    }
}

#[tokio::test]
async fn asr_cancel_returns_barged_in() {
    let cancel = Arc::new(AtomicBool::new(false));
    let c = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(30)).await;
        c.store(true, Ordering::Relaxed);
    });

    let pipeline = VoicePipeline {
        asr: Arc::new(SlowAsr),
        llm: Arc::new(TokenLlm),
        tts: Arc::new(ChunkTts),
        store: Store::connect_lazy("postgres://luma:luma@127.0.0.1:1/nodb").expect("lazy pool"),
        system_prompt: "test".into(),
        voice: VoiceConfig::default(),
        runtime: None,
        context_turns: 0,
    };

    let (tx, _rx) = mpsc::channel(8);
    let pcm = vec![100i16; 1600];
    let report = pipeline
        .run_turn(uuid::Uuid::new_v4(), &pcm, tx, cancel, None)
        .await
        .expect("run_turn");

    assert!(report.barged_in);
    assert!(report.response.is_empty());
}
