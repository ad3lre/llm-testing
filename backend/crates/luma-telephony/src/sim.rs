//! Simulated audio: WAV replay and helpers used by `POST /sim/calls`.

use std::io::Cursor;

use luma_voice::audio::{frames_from_pcm, resample_to_16k, AudioFrame, SAMPLE_RATE};

use crate::{AudioSource, TelephonyError};

/// Decode WAV bytes into 16 kHz mono i16 PCM.
pub fn decode_wav_to_16k(bytes: &[u8]) -> Result<Vec<i16>, TelephonyError> {
    let reader = hound::WavReader::new(Cursor::new(bytes))
        .map_err(|e| TelephonyError::Wav(e.to_string()))?;
    let spec = reader.spec();

    // Collect samples as i16 regardless of source format.
    let samples: Vec<i16> = match spec.sample_format {
        hound::SampleFormat::Int => match spec.bits_per_sample {
            16 => reader
                .into_samples::<i16>()
                .collect::<Result<_, _>>()
                .map_err(|e| TelephonyError::Wav(e.to_string()))?,
            _ => reader
                .into_samples::<i32>()
                .map(|s| s.map(|v| (v >> 16) as i16))
                .collect::<Result<_, _>>()
                .map_err(|e| TelephonyError::Wav(e.to_string()))?,
        },
        hound::SampleFormat::Float => reader
            .into_samples::<f32>()
            .map(|s| s.map(|v| (v.clamp(-1.0, 1.0) * i16::MAX as f32) as i16))
            .collect::<Result<_, _>>()
            .map_err(|e| TelephonyError::Wav(e.to_string()))?,
    };

    // Downmix to mono if needed.
    let mono: Vec<i16> = if spec.channels > 1 {
        let ch = spec.channels as usize;
        samples
            .chunks(ch)
            .map(|frame| {
                let sum: i32 = frame.iter().map(|&s| s as i32).sum();
                (sum / ch as i32) as i16
            })
            .collect()
    } else {
        samples
    };

    Ok(resample_to_16k(&mono, spec.sample_rate))
}

/// WAV-backed [`AudioSource`] that yields 20 ms frames.
pub struct WavSource {
    frames: std::vec::IntoIter<AudioFrame>,
}

impl WavSource {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, TelephonyError> {
        let pcm = decode_wav_to_16k(bytes)?;
        let frames = frames_from_pcm(&pcm, SAMPLE_RATE);
        Ok(Self {
            frames: frames.into_iter(),
        })
    }
}

impl AudioSource for WavSource {
    fn next_frame(&mut self) -> Option<AudioFrame> {
        self.frames.next()
    }
}

#[cfg(test)]
mod tests {
    use super::decode_wav_to_16k;
    use std::io::Cursor;

    fn encode_wav(samples: &[i16], channels: u16, sample_rate: u32) -> Vec<u8> {
        let spec = hound::WavSpec {
            channels,
            sample_rate,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut buf = Vec::new();
        {
            let mut cursor = Cursor::new(&mut buf);
            let mut writer = hound::WavWriter::new(&mut cursor, spec).unwrap();
            for &s in samples {
                writer.write_sample(s).unwrap();
            }
            writer.finalize().unwrap();
        }
        buf
    }

    #[test]
    fn decodes_mono_16k_unchanged() {
        let samples = vec![0i16, 100, -100, 32_000, -32_000];
        let wav = encode_wav(&samples, 1, 16_000);
        assert_eq!(decode_wav_to_16k(&wav).unwrap(), samples);
    }

    #[test]
    fn downmixes_stereo_to_mono() {
        // Interleaved L/R pairs: (10,20) and (30,40) average to (15, 35).
        let wav = encode_wav(&[10, 20, 30, 40], 2, 16_000);
        assert_eq!(decode_wav_to_16k(&wav).unwrap(), vec![15i16, 35]);
    }

    #[test]
    fn upsamples_from_8k() {
        let wav = encode_wav(&[7i16; 50], 1, 8_000);
        assert_eq!(decode_wav_to_16k(&wav).unwrap().len(), 100);
    }
}
