//! Live microphone WebSocket: `WS /sim/calls/{id}/audio`.
//!
//! The client streams raw 16 kHz mono 16-bit little-endian PCM frames. The
//! server runs Silero VAD, and on end-of-utterance drives the voice
//! pipeline, streaming synthesized audio back as binary frames followed by a
//! JSON report.
//!
//! Barge-in: while the agent is responding, the receive loop keeps running VAD
//! on incoming frames. User speech triggers `BargeHandle::signal()` and a
//! `{"type":"barged_in"}` event so the client can stop playback immediately.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::response::IntoResponse;
use futures::{SinkExt, StreamExt};
use serde_json::json;
use tokio::sync::{mpsc, Mutex};

use luma_core::CallSession;
use luma_store::{CallMode, CallStatus};
use luma_voice::audio::{AudioFrame, FRAME_SAMPLES, SAMPLE_RATE};
use luma_voice::{SileroVad, Vad, VadEvent};

use crate::state::AppState;

/// Hard cap on a single buffered utterance (~30 s at 16 kHz).
const MAX_UTTERANCE_SAMPLES: usize = SAMPLE_RATE as usize * 30;
/// Cap partial frame reassembly buffer (~3 s of unprocessed bytes).
const MAX_PCM_BYTES: usize = FRAME_SAMPLES * 2 * 150;

/// Clears `responding` when the turn task ends (including on panic).
struct RespondingGuard(Arc<AtomicBool>);

impl RespondingGuard {
    fn enter(flag: &Arc<AtomicBool>) -> Self {
        flag.store(true, Ordering::Relaxed);
        Self(flag.clone())
    }
}

impl Drop for RespondingGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

pub async fn live_audio(
    ws: WebSocketUpgrade,
    State(st): State<AppState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    ws.on_upgrade(move |socket| handle_socket(socket, st, id))
}

async fn handle_socket(socket: WebSocket, st: AppState, client_id: String) {
    let session = match CallSession::begin(st.store.clone(), st.pipeline.clone(), CallMode::SimLive).await
    {
        Ok(s) => Arc::new(Mutex::new(s)),
        Err(e) => {
            let (mut sink, _) = socket.split();
            let _ = sink
                .send(Message::Text(
                    json!({ "type": "error", "error": e.to_string() })
                        .to_string()
                        .into(),
                ))
                .await;
            return;
        }
    };

    let call_id = session.lock().await.call_id;
    let barge = session.lock().await.barge_handle();
    st.emit(json!({ "type": "call_started", "call_id": call_id, "mode": "sim_live" }));

    let (out_tx, mut out_rx) = mpsc::channel::<Message>(256);
    let tts_sample_rate = std::env::var("TTS_SAMPLE_RATE")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(24_000_u32);

    let _ = out_tx
        .send(Message::Text(
            json!({
                "type": "ready",
                "call_id": call_id,
                "client_id": client_id,
                "tts_sample_rate": tts_sample_rate,
            })
            .to_string()
            .into(),
        ))
        .await;

    let responding = Arc::new(AtomicBool::new(false));
    let pending_utterances: Arc<Mutex<VecDeque<Vec<i16>>>> =
        Arc::new(Mutex::new(VecDeque::new()));

    let (mut ws_sink, mut ws_stream) = socket.split();

    let forward = tokio::spawn(async move {
        while let Some(msg) = out_rx.recv().await {
            if ws_sink.send(msg).await.is_err() {
                break;
            }
        }
    });

    let mut vad = SileroVad::with_defaults();
    let mut pcm_bytes: Vec<u8> = Vec::new();
    let mut utterance: Vec<i16> = Vec::new();
    let mut capturing = false;

    while let Some(msg) = ws_stream.next().await {
        let msg = match msg {
            Ok(m) => m,
            Err(_) => break,
        };

        match msg {
            Message::Binary(buf) => {
                pcm_bytes.extend_from_slice(&buf);
                if pcm_bytes.len() > MAX_PCM_BYTES {
                    pcm_bytes.drain(..pcm_bytes.len() - MAX_PCM_BYTES);
                }

                let frame_bytes = FRAME_SAMPLES * 2;
                let mut offset = 0;

                while pcm_bytes.len() - offset >= frame_bytes {
                    let samples: Vec<i16> = pcm_bytes[offset..offset + frame_bytes]
                        .chunks_exact(2)
                        .map(|c| i16::from_le_bytes([c[0], c[1]]))
                        .collect();
                    offset += frame_bytes;

                    vad.set_interrupt_mode(responding.load(Ordering::Relaxed));
                    let af = AudioFrame::new(samples, SAMPLE_RATE);
                    let event = vad.process(&af);

                    match event {
                        VadEvent::SpeechStart => {
                            if responding.load(Ordering::Relaxed) {
                                barge.signal();
                                let _ = out_tx
                                    .send(Message::Text(
                                        json!({ "type": "barged_in" }).to_string().into(),
                                    ))
                                    .await;
                            }
                            capturing = true;
                            utterance.clear();
                            utterance.extend_from_slice(&af.samples);
                        }
                        VadEvent::Speaking => {
                            if capturing && utterance.len() < MAX_UTTERANCE_SAMPLES {
                                utterance.extend_from_slice(&af.samples);
                            }
                        }
                        VadEvent::SpeechEnd => {
                            if capturing {
                                utterance.extend_from_slice(&af.samples);
                                capturing = false;

                                if responding.load(Ordering::Relaxed) {
                                    if !utterance.is_empty() {
                                        pending_utterances
                                            .lock()
                                            .await
                                            .push_back(std::mem::take(&mut utterance));
                                    }
                                } else if !utterance.is_empty() {
                                    spawn_turn(
                                        session.clone(),
                                        responding.clone(),
                                        pending_utterances.clone(),
                                        out_tx.clone(),
                                        std::mem::take(&mut utterance),
                                    );
                                } else {
                                    utterance.clear();
                                }
                            }
                        }
                        VadEvent::None => {}
                    }
                }
                pcm_bytes.drain(..offset);
            }
            Message::Text(text) => {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
                    if v.get("type").and_then(|t| t.as_str()) == Some("barge_in")
                        && responding.load(Ordering::Relaxed)
                    {
                        barge.signal();
                        let _ = out_tx
                            .send(Message::Text(
                                json!({ "type": "barged_in" }).to_string().into(),
                            ))
                            .await;
                    }
                }
            }
            Message::Close(_) => break,
            _ => {}
        }
    }

    forward.abort();
    barge.signal();
    let _ = session
        .lock()
        .await
        .end(CallStatus::Completed)
        .await;
    st.emit(json!({ "type": "call_ended", "call_id": call_id }));
}

fn spawn_turn(
    session: Arc<Mutex<CallSession>>,
    responding: Arc<AtomicBool>,
    pending: Arc<Mutex<VecDeque<Vec<i16>>>>,
    out_tx: mpsc::Sender<Message>,
    utterance: Vec<i16>,
) {
    if utterance.is_empty() {
        return;
    }

    tokio::spawn(async move {
        let _guard = RespondingGuard::enter(&responding);
        let mut current = utterance;

        loop {
            if current.is_empty() {
                current = pending.lock().await.pop_front().unwrap_or_default();
                if current.is_empty() {
                    break;
                }
            }

            let _ = out_tx
                .send(Message::Text(json!({ "type": "transcribing" }).to_string().into()))
                .await;

            let (audio_tx, mut audio_rx) = mpsc::channel::<Vec<u8>>(1024);
            let (phase_tx, mut phase_rx) = mpsc::channel::<&'static str>(8);
            let phase_out = out_tx.clone();
            let phase_task = tokio::spawn(async move {
                while let Some(phase) = phase_rx.recv().await {
                    let msg_type = match phase {
                        "thinking" => "processing",
                        other => other,
                    };
                    let _ = phase_out
                        .send(Message::Text(
                            json!({ "type": msg_type }).to_string().into(),
                        ))
                        .await;
                }
            });

            let utterance = std::mem::take(&mut current);

            let turn = async {
                let (call_id, pipeline) = {
                    let mut sess = session.lock().await;
                    sess.begin_turn();
                    (sess.call_id, sess.pipeline().clone())
                };
                let cancel = session.lock().await.barge_handle().cancel_flag();

                let report = pipeline
                    .run_turn(call_id, &utterance, audio_tx, cancel, Some(phase_tx))
                    .await;

                let mut sess = session.lock().await;
                match report {
                    Ok(report) => {
                        sess.finish_turn(&report);
                        Ok(report)
                    }
                    Err(e) => {
                        sess.recover_after_error();
                        Err(e)
                    }
                }
            };

            let drain = async {
                while let Some(chunk) = audio_rx.recv().await {
                    if out_tx
                        .send(Message::Binary(Bytes::from(chunk)))
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
            };

            let (result, _) = tokio::join!(turn, drain);
            phase_task.abort();
            let failed = result.is_err();

            let payload = match &result {
                Ok(report) => json!({
                    "type": "turn_complete",
                    "transcript": report.transcript,
                    "response": report.response,
                    "barged_in": report.barged_in,
                    "first_audible_ms": report.first_audible_ms,
                    "total_turn_ms": report.total_turn_ms,
                    "latency": {
                        "asr_complete_ms": report.latency.asr_complete_ms,
                        "llm_first_token_ms": report.latency.llm_first_token_ms,
                        "tts_first_chunk_ms": report.latency.tts_first_chunk_ms,
                        "playback_start_ms": report.latency.playback_start_ms,
                        "total_turn_ms": report.latency.total_turn_ms,
                    },
                }),
                Err(e) => json!({ "type": "error", "error": e.to_string() }),
            };
            let _ = out_tx
                .send(Message::Text(payload.to_string().into()))
                .await;

            if failed {
                break;
            }

            current = pending.lock().await.pop_front().unwrap_or_default();
        }
    });
}
