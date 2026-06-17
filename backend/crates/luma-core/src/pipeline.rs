//! Voice orchestration: ASR → LLM (streaming) → TTS, with sentence-level
//! pipelining and barge-in cancellation.
//!
//! The pipeline begins TTS on the first completed sentence so the first audible
//! response can land under the 1 s target. A shared cancellation flag (set by
//! the VAD on user speech) stops synthesis/playback immediately for barge-in.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::RwLock;

use futures::StreamExt;
use tokio::sync::{mpsc, Mutex};
use tokio::time::{sleep_until, Instant};
use uuid::Uuid;

use luma_llm::{LlmClient, Message};
use luma_store::{Store, TurnRole};
use luma_tts::{TtsClient, VoiceConfig};
use luma_voice::SpeechRecognizer;

use crate::cancel::race_cancel;
use crate::metrics::LatencyTracker;

#[derive(Debug, thiserror::Error)]
pub enum PipelineError {
    #[error("asr error: {0}")]
    Asr(#[from] luma_voice::AsrError),
    #[error("llm error: {0}")]
    Llm(#[from] luma_llm::LlmError),
    #[error("tts error: {0}")]
    Tts(#[from] luma_tts::TtsError),
    #[error("store error: {0}")]
    Store(#[from] luma_store::StoreError),
}

/// Per-stage latency snapshot (ms from speech end).
#[derive(Debug, Clone, Default)]
pub struct LatencySnapshot {
    pub asr_complete_ms: Option<i32>,
    pub llm_first_token_ms: Option<i32>,
    pub tts_first_chunk_ms: Option<i32>,
    pub playback_start_ms: Option<i32>,
    pub total_turn_ms: Option<i32>,
}

/// Result of running a single turn.
#[derive(Debug, Clone)]
pub struct TurnReport {
    pub transcript: String,
    pub response: String,
    pub barged_in: bool,
    pub first_audible_ms: Option<i32>,
    pub total_turn_ms: Option<i32>,
    pub latency: LatencySnapshot,
}

/// Live overrides for prompt + voice (updated from admin settings).
#[derive(Debug, Clone)]
pub struct RuntimeVoice {
    pub system_prompt: String,
    pub voice: VoiceConfig,
}

/// Wires together the voice components for a call. Cheap to clone (all `Arc`).
#[derive(Clone)]
pub struct VoicePipeline {
    pub asr: Arc<dyn SpeechRecognizer>,
    pub llm: Arc<dyn LlmClient>,
    pub tts: Arc<dyn TtsClient>,
    pub store: Store,
    pub system_prompt: String,
    pub voice: VoiceConfig,
    pub runtime: Option<Arc<RwLock<RuntimeVoice>>>,
    /// How many prior turns to include as LLM context.
    pub context_turns: i64,
}

impl VoicePipeline {
    /// Run one full turn for an utterance (16 kHz mono PCM).
    ///
    /// Audio chunks are sent on `audio_tx`. If `cancel` flips to `true`
    /// (barge-in), synthesis stops as soon as the current chunk loop notices.
    pub async fn run_turn(
        &self,
        call_id: Uuid,
        pcm: &[i16],
        audio_tx: mpsc::Sender<Vec<u8>>,
        cancel: Arc<AtomicBool>,
        phase_tx: Option<mpsc::Sender<&'static str>>,
    ) -> Result<TurnReport, PipelineError> {
        let mut tracker = LatencyTracker::start(call_id);

        if pcm.is_empty() {
            return Ok(empty_report(tracker.finish().total_turn_ms));
        }

        // 1. ASR (cancellable — abort if user barges in during transcription)
        let pcm_owned = pcm.to_vec();
        let asr = self.asr.clone();
        let transcript = match race_cancel(
            cancel.clone(),
            async move { asr.transcribe_utterance(&pcm_owned).await },
        )
        .await
        {
            Some(Ok(t)) => t,
            Some(Err(e)) => return Err(e.into()),
            None => {
                return Ok(cancelled_report(tracker.finish().total_turn_ms));
            }
        };
        tracker.mark_asr_complete();
        let user_text = transcript.text.trim().to_string();
        emit_phase(&phase_tx, "thinking").await;

        if cancel.load(Ordering::Relaxed) {
            return Ok(TurnReport {
                transcript: user_text,
                response: String::new(),
                barged_in: true,
                first_audible_ms: None,
                total_turn_ms: tracker.finish().total_turn_ms,
                latency: snapshot_from_tracker(&tracker),
            });
        }

        if user_text.is_empty() {
            return Ok(empty_report(tracker.finish().total_turn_ms));
        }

        let (system_prompt, voice) = self.active_voice().await;

        // Persist user turn in background — don't block LLM on a DB round trip.
        {
            let store = self.store.clone();
            let text = user_text.clone();
            tokio::spawn(async move {
                let _ = store
                    .insert_turn(call_id, TurnRole::User, &text, None, None)
                    .await;
            });
        }

        // Build context from prior turns + current utterance (not yet in DB).
        let mut messages = vec![Message::system(system_prompt)];
        for t in self.store.recent_turns(call_id, self.context_turns).await? {
            let role = match t.role.as_str() {
                "assistant" => luma_llm::Role::Assistant,
                "system" => luma_llm::Role::System,
                _ => luma_llm::Role::User,
            };
            messages.push(Message {
                role,
                content: t.text,
            });
        }
        messages.push(Message {
            role: luma_llm::Role::User,
            content: user_text.clone(),
        });

        // TTS worker: synthesize queued sentences while LLM keeps streaming.
        let tracker = Arc::new(Mutex::new(tracker));
        let (speak_tx, mut speak_rx) = mpsc::channel::<String>(16);
        let tts_worker = {
            let pipeline = self.clone();
            let audio_tx = audio_tx.clone();
            let cancel = cancel.clone();
            let tracker = tracker.clone();
            let voice = voice.clone();
            tokio::spawn(async move {
                let mut barged = false;
                while let Some(text) = speak_rx.recv().await {
                    if cancel.load(Ordering::Relaxed) {
                        barged = true;
                        break;
                    }
                    match pipeline
                        .speak_sentence(&text, &voice, &audio_tx, &cancel, &tracker)
                        .await
                    {
                        Ok(true) => {
                            barged = true;
                            break;
                        }
                        Ok(false) => {}
                        Err(e) => {
                            tracing::error!(error = %e, "tts synthesis failed");
                            barged = true;
                            break;
                        }
                    }
                }
                barged
            })
        };

        // Stream LLM tokens; enqueue phrases for TTS while the worker synthesizes in parallel.
        let mut token_stream = self.llm.stream_response(&messages).await?;
        let mut full_response = String::new();
        let mut sentence = String::new();
        let mut barged_in = false;
        let stall_ms = tts_stall_flush_ms();
        let mut stall_deadline = Instant::now() + Duration::from_millis(stall_ms);

        'outer: loop {
            if cancel.load(Ordering::Relaxed) {
                barged_in = true;
                break;
            }

            let next = if stall_ms > 0 && !sentence.trim().is_empty() {
                tokio::select! {
                    _ = crate::cancel::wait_for_cancel(&cancel) => {
                        barged_in = true;
                        break 'outer;
                    }
                    _ = sleep_until(stall_deadline) => None,
                    item = token_stream.next() => item,
                }
            } else {
                tokio::select! {
                    _ = crate::cancel::wait_for_cancel(&cancel) => {
                        barged_in = true;
                        break 'outer;
                    }
                    item = token_stream.next() => item,
                }
            };

            if next.is_none() {
                if stall_ms > 0 && sentence.trim().len() >= tts_min_phrase_chars() {
                    let to_speak = std::mem::take(&mut sentence);
                    if speak_tx.send(to_speak).await.is_err() {
                        barged_in = true;
                        break 'outer;
                    }
                    stall_deadline = Instant::now() + Duration::from_millis(stall_ms);
                    continue;
                }
                break;
            }

            let tok = next.unwrap()?;
            {
                let mut t = tracker.lock().await;
                t.mark_llm_first_token();
            }
            full_response.push_str(&tok);
            sentence.push_str(&tok);
            stall_deadline = Instant::now() + Duration::from_millis(stall_ms);

            if should_flush_to_tts(&sentence) {
                let to_speak = std::mem::take(&mut sentence);
                if speak_tx.send(to_speak).await.is_err() {
                    barged_in = true;
                    break 'outer;
                }
            }
        }

        if !barged_in && !sentence.trim().is_empty() {
            if speak_tx.send(sentence.trim().to_string()).await.is_err() {
                barged_in = true;
            }
        }

        drop(speak_tx);
        if tts_worker.await.unwrap_or(false) {
            barged_in = true;
        }

        let mut tracker = Arc::try_unwrap(tracker)
            .expect("tts worker finished")
            .into_inner();

        let response_text = full_response.trim();
        if !response_text.is_empty() {
            let assistant_turn = self
                .store
                .insert_turn(
                    call_id,
                    TurnRole::Assistant,
                    response_text,
                    None,
                    tracker.first_audible_ms(),
                )
                .await?;
            tracker.set_turn_id(assistant_turn.id);
        }
        let metrics = tracker.finish();
        self.store.insert_metrics(&metrics).await?;

        Ok(TurnReport {
            transcript: user_text,
            response: full_response.trim().to_string(),
            barged_in,
            first_audible_ms: metrics.playback_start_ms,
            total_turn_ms: metrics.total_turn_ms,
            latency: LatencySnapshot {
                asr_complete_ms: metrics.asr_complete_ms,
                llm_first_token_ms: metrics.llm_first_token_ms,
                tts_first_chunk_ms: metrics.tts_first_chunk_ms,
                playback_start_ms: metrics.playback_start_ms,
                total_turn_ms: metrics.total_turn_ms,
            },
        })
    }

    /// Synthesize one sentence and stream chunks. Returns `Ok(true)` if barge-in
    /// cancelled playback.
    async fn active_voice(&self) -> (String, VoiceConfig) {
        if let Some(rt) = &self.runtime {
            let guard = rt.read().await;
            return (guard.system_prompt.clone(), guard.voice.clone());
        }
        (self.system_prompt.clone(), self.voice.clone())
    }

    async fn speak_sentence(
        &self,
        text: &str,
        voice: &VoiceConfig,
        audio_tx: &mpsc::Sender<Vec<u8>>,
        cancel: &Arc<AtomicBool>,
        tracker: &Arc<Mutex<LatencyTracker>>,
    ) -> Result<bool, PipelineError> {
        let text = text.trim();
        if text.is_empty() {
            return Ok(false);
        }
        if cancel.load(Ordering::Relaxed) {
            return Ok(true);
        }
        let mut audio = self.tts.synthesize(text, voice).await?;
        while let Some(chunk) = audio.next().await {
            if cancel.load(Ordering::Relaxed) {
                return Ok(true);
            }
            let chunk = chunk?;
            {
                let mut t = tracker.lock().await;
                t.mark_tts_first_chunk();
            }
            if audio_tx.send(chunk.to_vec()).await.is_err() {
                return Ok(true);
            }
            {
                let mut t = tracker.lock().await;
                t.mark_playback_start();
            }
        }
        Ok(false)
    }
}

async fn emit_phase(tx: &Option<mpsc::Sender<&'static str>>, phase: &'static str) {
    if let Some(t) = tx {
        let _ = t.send(phase).await;
    }
}

fn empty_report(total_turn_ms: Option<i32>) -> TurnReport {
    TurnReport {
        transcript: String::new(),
        response: String::new(),
        barged_in: false,
        first_audible_ms: None,
        total_turn_ms,
        latency: LatencySnapshot {
            total_turn_ms,
            ..Default::default()
        },
    }
}

fn cancelled_report(total_turn_ms: Option<i32>) -> TurnReport {
    TurnReport {
        transcript: String::new(),
        response: String::new(),
        barged_in: true,
        first_audible_ms: None,
        total_turn_ms,
        latency: LatencySnapshot {
            total_turn_ms,
            ..Default::default()
        },
    }
}

fn snapshot_from_tracker(tracker: &LatencyTracker) -> LatencySnapshot {
    LatencySnapshot {
        asr_complete_ms: tracker.asr_complete_ms(),
        llm_first_token_ms: tracker.llm_first_token_ms(),
        tts_first_chunk_ms: tracker.tts_first_chunk_ms(),
        playback_start_ms: tracker.playback_start_ms(),
        total_turn_ms: None,
    }
}

/// Minimum characters before flushing a completed sentence to TTS.
fn tts_min_phrase_chars() -> usize {
    std::env::var("TTS_MIN_PHRASE_CHARS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(12)
}

/// Flush partial LLM text to TTS if the model pauses mid-utterance (no `.` yet).
fn tts_stall_flush_ms() -> u64 {
    std::env::var("TTS_STALL_FLUSH_MS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(450)
}

/// Whether buffered LLM text should be sent to the TTS worker.
fn should_flush_to_tts(sentence: &str) -> bool {
    let trimmed = sentence.trim();
    if trimmed.is_empty() {
        return false;
    }
    if !ends_sentence(sentence) {
        return false;
    }
    trimmed.len() >= tts_min_phrase_chars()
}

/// Heuristic sentence-boundary detector for streaming TTS.
///
/// A trailing `.`/`!`/`?` ends a sentence, except a `.` preceded by a digit
/// (e.g. "3.14", "$2.50"), which is almost always a decimal mid-utterance
/// rather than a real sentence boundary. Splitting there would hand a number
/// fragment to TTS and break prosody.
fn ends_sentence(buf: &str) -> bool {
    let trimmed = buf.trim_end();
    if trimmed.len() < 2 {
        return false;
    }
    let mut rev = trimmed.chars().rev();
    match rev.next() {
        Some('!') | Some('?') => true,
        Some('.') => !rev.next().is_some_and(|c| c.is_ascii_digit()),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::ends_sentence;

    #[test]
    fn detects_sentence_terminators() {
        assert!(ends_sentence("Hello there."));
        assert!(ends_sentence("Really?"));
        assert!(ends_sentence("Stop!  "));
    }

    #[test]
    fn ignores_incomplete_fragments() {
        assert!(!ends_sentence("Hello there"));
        assert!(!ends_sentence("one, two and"));
        assert!(!ends_sentence(""));
        // A lone terminator is not a sentence.
        assert!(!ends_sentence("."));
    }

    #[test]
    fn does_not_split_on_decimal_points() {
        // Mid-stream decimals must not be treated as sentence ends.
        assert!(!ends_sentence("It costs 3."));
        assert!(!ends_sentence("Pi is roughly 3.14"));
        // A real boundary after a number still works.
        assert!(ends_sentence("There are 3 items."));
        assert!(ends_sentence("Are there 3?"));
    }
}
