//! Voice activity detection using Silero (via `rustvani-vad`).
//!
//! Feeds 16 kHz mono PCM through a Silero inference engine and Pipecat-compatible
//! state machine. Supports stricter thresholds during agent playback (barge-in).

use rustvani_vad::{SileroVad as SileroEngine, StateMachine, VadParams, VadState as RvState};

use crate::audio::AudioFrame;

/// Events emitted as frames are processed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VadEvent {
    /// No change in speech state for this frame.
    None,
    /// Speech just started (onset).
    SpeechStart,
    /// Speech is ongoing.
    Speaking,
    /// End of utterance detected after sustained silence.
    SpeechEnd,
}

pub trait Vad: Send {
    /// Feed one frame; returns the resulting event.
    fn process(&mut self, frame: &AudioFrame) -> VadEvent;
    /// Reset internal state between utterances.
    fn reset(&mut self);
}

/// Configuration for the Silero-backed VAD.
#[derive(Debug, Clone)]
pub struct VadConfig {
    pub params: VadParams,
    pub interrupt_params: VadParams,
}

fn env_f32(key: &str, default: f32) -> f32 {
    std::env::var(key)
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(default)
}

impl Default for VadConfig {
    fn default() -> Self {
        Self::from_env()
    }
}

impl VadConfig {
    /// Load thresholds from env (`VAD_START_SECS`, `VAD_STOP_SECS`, etc.).
    pub fn from_env() -> Self {
        let start = env_f32("VAD_START_SECS", 0.12);
        let stop = env_f32("VAD_STOP_SECS", 0.12);
        Self {
            params: VadParams {
                confidence: env_f32("VAD_CONFIDENCE", 0.5),
                min_volume: env_f32("VAD_MIN_VOLUME", 0.45),
                start_secs: start,
                stop_secs: stop,
            },
            interrupt_params: VadParams {
                confidence: env_f32("VAD_INTERRUPT_CONFIDENCE", 0.62),
                min_volume: env_f32("VAD_INTERRUPT_MIN_VOLUME", 0.55),
                start_secs: env_f32("VAD_INTERRUPT_START_SECS", 0.10),
                stop_secs: env_f32("VAD_INTERRUPT_STOP_SECS", 0.12),
            },
        }
    }
}

/// Silero VAD (pure Rust, bundled weights).
pub struct SileroVad {
    engine: SileroEngine,
    sm: StateMachine,
    cfg: VadConfig,
    interrupt_mode: bool,
    speaking: bool,
    pcm_scratch: Vec<u8>,
}

impl SileroVad {
    pub fn new(cfg: VadConfig) -> Result<Self, String> {
        Ok(Self {
            engine: SileroEngine::new()?,
            sm: StateMachine::new(16_000, cfg.params.clone()),
            cfg,
            interrupt_mode: false,
            speaking: false,
            pcm_scratch: Vec::with_capacity(2048),
        })
    }

    pub fn with_defaults() -> Self {
        Self::new(VadConfig::default()).expect("bundled Silero VAD weights")
    }

    /// Use stricter thresholds while agent TTS is playing (barge-in detection).
    pub fn set_interrupt_mode(&mut self, on: bool) {
        if self.interrupt_mode == on {
            return;
        }
        self.interrupt_mode = on;
        let params = if on {
            self.cfg.interrupt_params.clone()
        } else {
            self.cfg.params.clone()
        };
        let prev = self.sm.state;
        self.sm = StateMachine::new(16_000, params);
        self.sm.state = prev;
        self.engine.reset_state();
    }

    pub fn is_speaking(&self) -> bool {
        self.speaking
    }

    fn frame_to_bytes(frame: &AudioFrame, out: &mut Vec<u8>) {
        out.clear();
        out.reserve(frame.samples.len() * 2);
        for &s in &frame.samples {
            out.extend_from_slice(&s.to_le_bytes());
        }
    }

    fn map_state_transition(prev: RvState, next: RvState) -> VadEvent {
        let was_in_utterance = matches!(prev, RvState::Speaking | RvState::Stopping);
        if !was_in_utterance && next == RvState::Speaking {
            return VadEvent::SpeechStart;
        }
        if was_in_utterance && next == RvState::Quiet {
            return VadEvent::SpeechEnd;
        }
        if matches!(next, RvState::Speaking | RvState::Stopping) {
            return VadEvent::Speaking;
        }
        VadEvent::None
    }
}

impl Vad for SileroVad {
    fn process(&mut self, frame: &AudioFrame) -> VadEvent {
        Self::frame_to_bytes(frame, &mut self.pcm_scratch);
        let mut chunk = std::mem::take(&mut self.pcm_scratch);
        let mut last_event = VadEvent::None;

        while let Some(window) = self.sm.next_window(&chunk) {
            chunk.clear();
            let confidence = match self.engine.infer(&window) {
                Ok(c) => c,
                Err(_) => continue,
            };
            let prev = self.sm.state;
            let next = self.sm.advance(confidence, &window);
            let event = Self::map_state_transition(prev, next);
            if event != VadEvent::None {
                last_event = event;
            }
        }

        match last_event {
            VadEvent::SpeechStart => {
                self.speaking = true;
                VadEvent::SpeechStart
            }
            VadEvent::SpeechEnd => {
                self.speaking = false;
                VadEvent::SpeechEnd
            }
            VadEvent::Speaking => {
                self.speaking = true;
                VadEvent::Speaking
            }
            VadEvent::None => VadEvent::None,
        }
    }

    fn reset(&mut self) {
        self.pcm_scratch.clear();
        self.speaking = false;
        self.sm.reset();
        self.engine.reset_state();
        self.pcm_scratch.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::{SileroVad, Vad, VadEvent};
    use crate::audio::{AudioFrame, FRAME_SAMPLES, SAMPLE_RATE};

    #[test]
    fn silero_engine_loads() {
        let _vad = SileroVad::with_defaults();
    }

    #[test]
    fn silence_stays_quiet() {
        let mut vad = SileroVad::with_defaults();
        let silent = AudioFrame::new(vec![0; FRAME_SAMPLES], SAMPLE_RATE);
        for _ in 0..20 {
            assert_ne!(vad.process(&silent), VadEvent::SpeechStart);
        }
        assert!(!vad.is_speaking());
    }

    #[test]
    fn reset_clears_state() {
        let mut vad = SileroVad::with_defaults();
        vad.reset();
        assert!(!vad.is_speaking());
    }
}
