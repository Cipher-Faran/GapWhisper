//! Real-time `cpal` audio I/O streams and strictly bounded 16-bit PCM `.WAV`
//! capsule export/import with SHA-256 verification.

use crate::modem::SAMPLE_RATE;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use hound::{SampleFormat, WavReader, WavSpec, WavWriter};
use sha2::{Digest, Sha256};
use std::io::Cursor;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use thiserror::Error;

/// Strict maximum accepted `.WAV` capsule size (2 MB) to prevent parser DoS.
pub const MAX_WAV_BYTES: usize = 2 * 1024 * 1024;
/// Maximum samples permitted when decoding a `.WAV` capsule (~20s @ 48 kHz).
pub const MAX_WAV_SAMPLES: usize = MAX_WAV_BYTES / 2;

#[derive(Debug, Error)]
pub enum AudioError {
    #[error(".WAV capsule exceeds maximum allowed size of 2 MB")]
    WavTooLarge,
    #[error("invalid or unsupported .WAV header (expected 16-bit mono PCM @ 48 kHz)")]
    InvalidWavFormat,
    #[error("failed to encode/decode .WAV stream: {0}")]
    WavCodec(String),
    #[error("no audio device available: {0}")]
    NoDevice(String),
    #[error("audio stream error: {0}")]
    StreamError(String),
}

pub struct WavCapsule {
    pub bytes: Vec<u8>,
    pub sha256_hex: String,
}

/// Computes lowercase hex SHA-256 digest of a byte slice.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    hex::encode(digest)
}

/// Encodes mono `f32` PCM samples into a 16-bit PCM `.WAV` capsule with SHA-256 digest.
pub fn export_wav_capsule(samples: &[f32]) -> Result<WavCapsule, AudioError> {
    if samples.len() > MAX_WAV_SAMPLES {
        return Err(AudioError::WavTooLarge);
    }

    let spec = WavSpec {
        channels: 1,
        sample_rate: SAMPLE_RATE,
        bits_per_sample: 16,
        sample_format: SampleFormat::Int,
    };

    let mut buffer = Vec::with_capacity(44 + samples.len() * 2);
    {
        let mut writer = WavWriter::new(Cursor::new(&mut buffer), spec)
            .map_err(|e| AudioError::WavCodec(e.to_string()))?;
        for &s in samples {
            let clamped = s.clamp(-1.0, 1.0);
            let pcm = (clamped * i16::MAX as f32) as i16;
            writer
                .write_sample(pcm)
                .map_err(|e| AudioError::WavCodec(e.to_string()))?;
        }
        writer
            .finalize()
            .map_err(|e| AudioError::WavCodec(e.to_string()))?;
    }

    if buffer.len() > MAX_WAV_BYTES {
        return Err(AudioError::WavTooLarge);
    }

    let digest = sha256_hex(&buffer);
    Ok(WavCapsule {
        bytes: buffer,
        sha256_hex: digest,
    })
}

/// Strictly validates RIFF/WAVE header bounds and decodes 16-bit mono PCM samples.
pub fn import_wav_capsule(wav_bytes: &[u8]) -> Result<(Vec<f32>, String), AudioError> {
    if wav_bytes.len() < 44 || wav_bytes.len() > MAX_WAV_BYTES {
        return Err(if wav_bytes.len() > MAX_WAV_BYTES {
            AudioError::WavTooLarge
        } else {
            AudioError::InvalidWavFormat
        });
    }

    if &wav_bytes[0..4] != b"RIFF" || &wav_bytes[8..12] != b"WAVE" {
        return Err(AudioError::InvalidWavFormat);
    }

    let digest = sha256_hex(wav_bytes);
    let mut reader = WavReader::new(Cursor::new(wav_bytes))
        .map_err(|e| AudioError::WavCodec(e.to_string()))?;
    let spec = reader.spec();

    if spec.sample_format != SampleFormat::Int
        || spec.bits_per_sample != 16
        || spec.channels != 1
        || spec.sample_rate != SAMPLE_RATE
    {
        return Err(AudioError::InvalidWavFormat);
    }

    let total = reader.len() as usize;
    if total > MAX_WAV_SAMPLES {
        return Err(AudioError::WavTooLarge);
    }

    let mut samples = Vec::with_capacity(total);
    for s in reader.samples::<i16>() {
        let val = s.map_err(|e| AudioError::WavCodec(e.to_string()))?;
        samples.push(val as f32 / i16::MAX as f32);
    }

    Ok((samples, digest))
}

/// Plays a mono `f32` PCM buffer on the default output device via `cpal`.
pub fn play_pcm_blocking(samples: Vec<f32>) -> Result<(), AudioError> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| AudioError::NoDevice("default output device not found".into()))?;
    let config = device
        .default_output_config()
        .map_err(|e| AudioError::StreamError(e.to_string()))?;

    let channels = config.channels() as usize;
    let total = samples.len();
    let idx = Arc::new(Mutex::new(0usize));
    let idx_cb = Arc::clone(&idx);
    let data = Arc::new(samples);
    let data_cb = Arc::clone(&data);

    let stream = device
        .build_output_stream(
            &config.into(),
            move |out: &mut [f32], _| {
                let mut pos = idx_cb.lock().unwrap_or_else(|e| e.into_inner());
                for frame in out.chunks_mut(channels) {
                    let s = if *pos < data_cb.len() {
                        let v = data_cb[*pos];
                        *pos += 1;
                        v
                    } else {
                        0.0
                    };
                    for ch in frame.iter_mut() {
                        *ch = s;
                    }
                }
            },
            |err| eprintln!("GapWhisper output stream error: {err}"),
            None,
        )
        .map_err(|e| AudioError::StreamError(e.to_string()))?;

    stream
        .play()
        .map_err(|e| AudioError::StreamError(e.to_string()))?;

    let duration_ms = ((total as f32 / SAMPLE_RATE as f32) * 1000.0).ceil() as u64 + 80;
    std::thread::sleep(Duration::from_millis(duration_ms.min(8_000)));
    Ok(())
}

/// Captures a bounded mono audio window from the default microphone via `cpal`.
pub fn capture_pcm_window(max_samples: usize, timeout_ms: u64) -> Result<Vec<f32>, AudioError> {
    let host = cpal::default_host();
    let device = host
        .default_input_device()
        .ok_or_else(|| AudioError::NoDevice("default input device not found".into()))?;
    let config = device
        .default_input_config()
        .map_err(|e| AudioError::StreamError(e.to_string()))?;

    let channels = config.channels() as usize;
    let buf = Arc::new(Mutex::new(Vec::with_capacity(max_samples.min(96_000))));
    let buf_cb = Arc::clone(&buf);

    let stream = device
        .build_input_stream(
            &config.into(),
            move |data: &[f32], _| {
                if let Ok(mut guard) = buf_cb.lock() {
                    if guard.len() >= max_samples {
                        return;
                    }
                    for frame in data.chunks(channels) {
                        if guard.len() >= max_samples {
                            break;
                        }
                        guard.push(frame[0]);
                    }
                }
            },
            |err| eprintln!("GapWhisper input stream error: {err}"),
            None,
        )
        .map_err(|e| AudioError::StreamError(e.to_string()))?;

    stream
        .play()
        .map_err(|e| AudioError::StreamError(e.to_string()))?;
    std::thread::sleep(Duration::from_millis(timeout_ms.min(1_000)));
    drop(stream);

    let captured = buf.lock().map(|g| g.clone()).unwrap_or_default();
    Ok(captured)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_capsule_roundtrip() {
        let samples: Vec<f32> = (0..480)
            .map(|i| (2.0 * std::f32::consts::PI * 1560.0 * i as f32 / SAMPLE_RATE as f32).sin() * 0.25)
            .collect();
        let capsule = export_wav_capsule(&samples).expect("export ok");
        assert!(capsule.bytes.len() > 44);
        let (decoded, digest) = import_wav_capsule(&capsule.bytes).expect("import ok");
        assert_eq!(digest, capsule.sha256_hex);
        assert_eq!(decoded.len(), samples.len());
    }

    #[test]
    fn invalid_wav_header_rejected() {
        let garbage = vec![0u8; 64];
        assert!(matches!(
            import_wav_capsule(&garbage),
            Err(AudioError::InvalidWavFormat)
        ));
    }

    #[test]
    fn oversized_wav_rejected() {
        let huge = vec![0u8; MAX_WAV_BYTES + 1];
        assert!(matches!(
            import_wav_capsule(&huge),
            Err(AudioError::WavTooLarge)
        ));
    }
}
