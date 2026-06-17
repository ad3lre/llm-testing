//! Voice state machine.
//!
//! ```text
//! Idle → Listening → Transcribing → Thinking → Synthesizing → Speaking → Listening
//! ```
//!
//! Barge-in: while `Speaking`, detected user speech forces a transition back to
//! `Listening` (after stopping TTS), targeting an interrupt latency < 250 ms.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoiceState {
    Idle,
    Listening,
    Transcribing,
    Thinking,
    Synthesizing,
    Speaking,
}

/// Inputs that drive state transitions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceEvent {
    /// Call accepted; begin listening.
    Start,
    /// VAD detected speech onset.
    SpeechStart,
    /// VAD detected end-of-utterance.
    SpeechEnd,
    /// ASR produced a final transcript.
    TranscriptReady,
    /// LLM produced its first sentence.
    ResponseSentence,
    /// TTS produced its first audio chunk.
    AudioReady,
    /// Playback finished.
    PlaybackComplete,
    /// User started speaking while the agent was talking.
    BargeIn,
    /// Call ended.
    Stop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidTransition {
    pub from: VoiceState,
    pub event: VoiceEvent,
}

impl VoiceState {
    /// Compute the next state for an event. Returns `Err` for transitions that
    /// are not part of the defined machine (callers may ignore or log these).
    pub fn next(self, event: VoiceEvent) -> Result<VoiceState, InvalidTransition> {
        use VoiceEvent as E;
        use VoiceState as S;

        let invalid = Err(InvalidTransition { from: self, event });

        // Stop and barge-in are valid from most states.
        if let E::Stop = event {
            return Ok(S::Idle);
        }
        if let E::BargeIn = event {
            // Only meaningful while producing/playing audio.
            return match self {
                S::Speaking | S::Synthesizing => Ok(S::Listening),
                _ => invalid,
            };
        }

        match (self, event) {
            (S::Idle, E::Start) => Ok(S::Listening),
            (S::Listening, E::SpeechStart) => Ok(S::Listening),
            (S::Listening, E::SpeechEnd) => Ok(S::Transcribing),
            (S::Transcribing, E::TranscriptReady) => Ok(S::Thinking),
            (S::Thinking, E::ResponseSentence) => Ok(S::Synthesizing),
            (S::Synthesizing, E::AudioReady) => Ok(S::Speaking),
            (S::Speaking, E::PlaybackComplete) => Ok(S::Listening),
            _ => invalid,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{VoiceEvent as E, VoiceState as S};

    #[test]
    fn happy_path_cycles_back_to_listening() {
        let states = [
            (S::Idle, E::Start, S::Listening),
            (S::Listening, E::SpeechEnd, S::Transcribing),
            (S::Transcribing, E::TranscriptReady, S::Thinking),
            (S::Thinking, E::ResponseSentence, S::Synthesizing),
            (S::Synthesizing, E::AudioReady, S::Speaking),
            (S::Speaking, E::PlaybackComplete, S::Listening),
        ];
        for (from, event, expected) in states {
            assert_eq!(from.next(event), Ok(expected), "{from:?} + {event:?}");
        }
    }

    #[test]
    fn barge_in_only_valid_while_producing_audio() {
        assert_eq!(S::Speaking.next(E::BargeIn), Ok(S::Listening));
        assert_eq!(S::Synthesizing.next(E::BargeIn), Ok(S::Listening));
        assert!(S::Listening.next(E::BargeIn).is_err());
        assert!(S::Idle.next(E::BargeIn).is_err());
    }

    #[test]
    fn stop_always_returns_to_idle() {
        for from in [S::Idle, S::Listening, S::Thinking, S::Speaking] {
            assert_eq!(from.next(E::Stop), Ok(S::Idle));
        }
    }

    #[test]
    fn invalid_transitions_are_rejected() {
        assert!(S::Idle.next(E::PlaybackComplete).is_err());
        assert!(S::Listening.next(E::AudioReady).is_err());
    }
}
