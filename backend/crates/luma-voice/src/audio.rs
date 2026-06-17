//! Audio framing and basic PCM utilities.
//!
//! Mic/ASR path uses 16 kHz mono 16-bit PCM. Agent TTS playback is 24 kHz+.

pub const SAMPLE_RATE: u32 = 16_000;
pub const FRAME_MS: usize = 20;
pub const FRAME_SAMPLES: usize = (SAMPLE_RATE as usize * FRAME_MS) / 1000; // 320

/// A fixed-duration frame of mono 16-bit PCM samples.
#[derive(Debug, Clone)]
pub struct AudioFrame {
    pub samples: Vec<i16>,
    pub sample_rate: u32,
}

impl AudioFrame {
    pub fn new(samples: Vec<i16>, sample_rate: u32) -> Self {
        Self {
            samples,
            sample_rate,
        }
    }

    /// Root-mean-square energy in the range [0.0, 1.0].
    pub fn rms(&self) -> f32 {
        if self.samples.is_empty() {
            return 0.0;
        }
        let sum: f64 = self
            .samples
            .iter()
            .map(|&s| {
                let f = s as f64 / i16::MAX as f64;
                f * f
            })
            .sum();
        ((sum / self.samples.len() as f64).sqrt()) as f32
    }

    pub fn duration_ms(&self) -> f32 {
        (self.samples.len() as f32 / self.sample_rate as f32) * 1000.0
    }
}

/// Split a flat PCM buffer into fixed-size frames (dropping any trailing partial frame).
pub fn frames_from_pcm(pcm: &[i16], sample_rate: u32) -> Vec<AudioFrame> {
    pcm.chunks_exact(FRAME_SAMPLES)
        .map(|c| AudioFrame::new(c.to_vec(), sample_rate))
        .collect()
}

/// Naive linear resampler to 16 kHz. Adequate for development; replace with a
/// proper polyphase resampler before production.
pub fn resample_to_16k(input: &[i16], from_rate: u32) -> Vec<i16> {
    if from_rate == SAMPLE_RATE || input.is_empty() {
        return input.to_vec();
    }
    let ratio = SAMPLE_RATE as f64 / from_rate as f64;
    let out_len = ((input.len() as f64) * ratio).round() as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let src = (i as f64 / ratio) as usize;
        out.push(input[src.min(input.len() - 1)]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{frames_from_pcm, resample_to_16k, AudioFrame, FRAME_SAMPLES, SAMPLE_RATE};

    #[test]
    fn rms_bounds() {
        assert_eq!(AudioFrame::new(vec![0; 100], SAMPLE_RATE).rms(), 0.0);
        let loud = AudioFrame::new(vec![i16::MAX; 100], SAMPLE_RATE).rms();
        assert!(loud > 0.99 && loud <= 1.0, "rms was {loud}");
    }

    #[test]
    fn framing_drops_partial_trailing_frame() {
        let pcm = vec![1i16; FRAME_SAMPLES * 2 + 5];
        let frames = frames_from_pcm(&pcm, SAMPLE_RATE);
        assert_eq!(frames.len(), 2);
        assert!(frames.iter().all(|f| f.samples.len() == FRAME_SAMPLES));
    }

    #[test]
    fn resample_is_identity_at_target_rate() {
        let pcm = vec![1i16, 2, 3, 4];
        assert_eq!(resample_to_16k(&pcm, SAMPLE_RATE), pcm);
    }

    #[test]
    fn resample_doubles_length_from_8k() {
        let pcm = vec![5i16; 100];
        let out = resample_to_16k(&pcm, 8_000);
        assert_eq!(out.len(), 200);
    }
}
