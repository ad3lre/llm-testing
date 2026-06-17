//! Session lifecycle: owns a call's state, cancellation flag, and pipeline.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use tokio::sync::mpsc;
use uuid::Uuid;

use luma_store::{CallMode, CallStatus, Store};

use crate::pipeline::{PipelineError, TurnReport, VoicePipeline};
use crate::state::{VoiceEvent, VoiceState};

#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    #[error("pipeline error: {0}")]
    Pipeline(#[from] PipelineError),
    #[error("store error: {0}")]
    Store(#[from] luma_store::StoreError),
}

/// Cloneable handle for signaling barge-in without holding the session mutex.
#[derive(Clone)]
pub struct BargeHandle {
    cancel: Arc<AtomicBool>,
}

impl BargeHandle {
    /// Stop in-progress synthesis/playback for the current turn.
    pub fn signal(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn cancel_flag(&self) -> Arc<AtomicBool> {
        self.cancel.clone()
    }
}

/// A live call session. Created when a (simulated or real) call begins.
pub struct CallSession {
    pub call_id: Uuid,
    pub mode: CallMode,
    state: VoiceState,
    pipeline: VoicePipeline,
    store: Store,
    /// Set by the VAD when the user speaks while the agent is talking.
    cancel: Arc<AtomicBool>,
}

impl CallSession {
    /// Register a new call row and return a session in the `Listening` state.
    pub async fn begin(
        store: Store,
        pipeline: VoicePipeline,
        mode: CallMode,
    ) -> Result<Self, SessionError> {
        let call = store.create_call(mode).await?;
        Ok(Self {
            call_id: call.id,
            mode,
            state: VoiceState::Listening,
            pipeline,
            store,
            cancel: Arc::new(AtomicBool::new(false)),
        })
    }

    pub fn state(&self) -> VoiceState {
        self.state
    }

    pub fn barge_handle(&self) -> BargeHandle {
        BargeHandle {
            cancel: self.cancel.clone(),
        }
    }

    pub fn pipeline(&self) -> &VoicePipeline {
        &self.pipeline
    }

    /// Apply a state-machine event, updating internal state if the transition
    /// is valid. Invalid transitions are ignored (and left to the caller to log).
    pub fn apply(&mut self, event: VoiceEvent) {
        if let Ok(next) = self.state.next(event) {
            self.state = next;
        }
    }

    /// Signal barge-in: stop any in-progress synthesis/playback.
    pub fn barge_in(&mut self) {
        self.barge_handle().signal();
        self.apply(VoiceEvent::BargeIn);
    }

    /// Reset cancel flag and advance to transcribing for a new turn.
    pub fn begin_turn(&mut self) {
        self.cancel.store(false, Ordering::Relaxed);
        self.apply(VoiceEvent::SpeechEnd);
    }

    /// Advance state machine after a successful turn.
    pub fn finish_turn(&mut self, report: &TurnReport) {
        self.apply(VoiceEvent::TranscriptReady);
        self.apply(VoiceEvent::ResponseSentence);
        self.apply(VoiceEvent::AudioReady);
        if report.barged_in {
            self.apply(VoiceEvent::BargeIn);
        } else {
            self.apply(VoiceEvent::PlaybackComplete);
        }
    }

    /// Return to listening after a pipeline failure so later turns still work.
    pub fn recover_after_error(&mut self) {
        self.state = VoiceState::Listening;
    }

    /// Process one utterance end-to-end. Audio is streamed on `audio_tx`.
    pub async fn handle_utterance(
        &mut self,
        pcm: &[i16],
        audio_tx: mpsc::Sender<Vec<u8>>,
    ) -> Result<TurnReport, SessionError> {
        self.begin_turn();
        let cancel = self.cancel.clone();
        let report = match self
            .pipeline
            .run_turn(self.call_id, pcm, audio_tx, cancel, None)
            .await
        {
            Ok(r) => r,
            Err(e) => {
                self.recover_after_error();
                return Err(e.into());
            }
        };
        self.finish_turn(&report);
        Ok(report)
    }

    /// End the call and mark its status.
    pub async fn end(&mut self, status: CallStatus) -> Result<(), SessionError> {
        self.apply(VoiceEvent::Stop);
        self.store.end_call(self.call_id, status).await?;
        Ok(())
    }
}
