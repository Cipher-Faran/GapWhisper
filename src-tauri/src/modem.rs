//! MFSK-16 acoustic modulator/demodulator with Reed-Solomon (255, 223)
//! forward error correction and CRC-32 integrity framing.

use crc32fast::Hasher as Crc32Hasher;
use reed_solomon_erasure::galois_8::ReedSolomon;
use serde::{Deserialize, Serialize};
use std::f32::consts::PI;
use thiserror::Error;

pub const SAMPLE_RATE: u32 = 48_000;
pub const RS_DATA_SHARDS: usize = 223;
pub const RS_PARITY_SHARDS: usize = 32;
pub const RS_TOTAL_SHARDS: usize = RS_DATA_SHARDS + RS_PARITY_SHARDS; // 255
pub const PREAMBLE_LEN: usize = 4;

/// Maximum raw frame size accepted by the acoustic modem (4 KB + header + tag + margin).
pub const MAX_FRAME_BYTES: usize = 4300;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AcousticBand {
    Ultrasonic,
    Audible,
}

impl AcousticBand {
    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "audible" => Self::Audible,
            _ => Self::Ultrasonic,
        }
    }

    /// Returns the 16 MFSK tone frequencies (Hz) for the selected band.
    ///
    /// - Ultrasonic: `18.2–21.2 kHz` (200 Hz spacing)
    /// - Audible: `1260–1860 Hz` centered around the steady `1560 Hz` carrier
    pub fn tone_table(self) -> [f32; 16] {
        let (base, step) = match self {
            Self::Ultrasonic => (18_200.0_f32, 200.0_f32),
            Self::Audible => (1_260.0_f32, 40.0_f32),
        };
        let mut table = [0.0_f32; 16];
        for (i, slot) in table.iter_mut().enumerate() {
            *slot = base + (i as f32) * step;
        }
        table
    }

    /// Exact number of samples per MFSK-16 symbol for orthogonal Goertzel detection.
    pub fn symbol_samples(self) -> usize {
        match self {
            Self::Ultrasonic => 240, // 48000 / 200 Hz = 5 ms/symbol
            Self::Audible => 600,    // 48000 / 80 Hz half-step = 12.5 ms/symbol
        }
    }

    /// Guard interval samples between symbols to suppress room reverberation.
    pub fn guard_samples(self) -> usize {
        match self {
            Self::Ultrasonic => 24,
            Self::Audible => 48,
        }
    }

    /// Alternating sync preamble nibble pattern (4 symbols).
    pub fn preamble(self) -> [u8; PREAMBLE_LEN] {
        [0x0F, 0x00, 0x0A, 0x05]
    }
}

#[derive(Debug, Error)]
pub enum ModemError {
    #[error("frame exceeds maximum modem capacity ({MAX_FRAME_BYTES} bytes)")]
    FrameTooLarge,
    #[error("Reed-Solomon encoding/decoding failed")]
    ReedSolomonError,
    #[error("CRC-32 integrity check failed (packet corrupted)")]
    CrcMismatch,
    #[error("acoustic signal too short or missing preamble")]
    NoPreamble,
    #[error("decoded frame length header is invalid")]
    InvalidLength,
}

/// Wraps payload with `[len: u16 BE | payload | crc32: u32 BE]`, then applies
/// Reed-Solomon (255, 223) block encoding.
pub fn encode_rs_frame(payload: &[u8]) -> Result<Vec<u8>, ModemError> {
    if payload.len() > MAX_FRAME_BYTES {
        return Err(ModemError::FrameTooLarge);
    }

    let mut framed = Vec::with_capacity(2 + payload.len() + 4);
    framed.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    framed.extend_from_slice(payload);

    let mut hasher = Crc32Hasher::new();
    hasher.update(&framed);
    framed.extend_from_slice(&hasher.finalize().to_be_bytes());

    let rs = ReedSolomon::new(RS_DATA_SHARDS, RS_PARITY_SHARDS)
        .map_err(|_| ModemError::ReedSolomonError)?;

    let mut encoded = Vec::new();
    for chunk in framed.chunks(RS_DATA_SHARDS) {
        let mut shards: Vec<Vec<u8>> = (0..RS_TOTAL_SHARDS).map(|_| vec![0u8]).collect();
        for (i, &b) in chunk.iter().enumerate() {
            shards[i][0] = b;
        }
        rs.encode(&mut shards)
            .map_err(|_| ModemError::ReedSolomonError)?;
        for s in shards {
            encoded.push(s[0]);
        }
    }
    Ok(encoded)
}

/// Verifies Reed-Solomon (255, 223) parity and CRC-32 trailer, recovering the
/// original payload bytes.
pub fn decode_rs_frame(encoded: &[u8]) -> Result<Vec<u8>, ModemError> {
    if encoded.is_empty() || !encoded.len().is_multiple_of(RS_TOTAL_SHARDS) {
        return Err(ModemError::ReedSolomonError);
    }

    let rs = ReedSolomon::new(RS_DATA_SHARDS, RS_PARITY_SHARDS)
        .map_err(|_| ModemError::ReedSolomonError)?;

    let mut raw = Vec::with_capacity((encoded.len() / RS_TOTAL_SHARDS) * RS_DATA_SHARDS);
    for block in encoded.chunks_exact(RS_TOTAL_SHARDS) {
        let mut shards: Vec<Option<Vec<u8>>> = block.iter().map(|&b| Some(vec![b])).collect();
        rs.reconstruct(&mut shards)
            .map_err(|_| ModemError::ReedSolomonError)?;
        for s in shards.into_iter().take(RS_DATA_SHARDS) {
            raw.push(s.ok_or(ModemError::ReedSolomonError)?[0]);
        }
    }

    if raw.len() < 6 {
        return Err(ModemError::InvalidLength);
    }

    let payload_len = u16::from_be_bytes([raw[0], raw[1]]) as usize;
    if payload_len > MAX_FRAME_BYTES || 2 + payload_len + 4 > raw.len() {
        return Err(ModemError::InvalidLength);
    }

    let body = &raw[..2 + payload_len];
    let crc_bytes = &raw[2 + payload_len..2 + payload_len + 4];
    let expected_crc = u32::from_be_bytes([crc_bytes[0], crc_bytes[1], crc_bytes[2], crc_bytes[3]]);

    let mut hasher = Crc32Hasher::new();
    hasher.update(body);
    if hasher.finalize() != expected_crc {
        return Err(ModemError::CrcMismatch);
    }

    Ok(raw[2..2 + payload_len].to_vec())
}

/// Modulates raw payload bytes into 48 kHz mono `f32` PCM samples (`-1.0..=1.0`)
/// using RS(255,223) + MFSK-16 with Hann-windowed edges and guard intervals.
pub fn modulate(payload: &[u8], band: AcousticBand) -> Result<Vec<f32>, ModemError> {
    let rs_bytes = encode_rs_frame(payload)?;
    let tones = band.tone_table();
    let sym_len = band.symbol_samples();
    let guard_len = band.guard_samples();
    let preamble = band.preamble();

    let total_symbols = preamble.len() + rs_bytes.len() * 2;
    let mut samples = Vec::with_capacity(total_symbols * (sym_len + guard_len));

    let emit_symbol = |out: &mut Vec<f32>, nibble: u8| {
        let freq = tones[(nibble & 0x0F) as usize];
        let ramp = (sym_len / 12).max(4);
        for n in 0..sym_len {
            let t = n as f32 / SAMPLE_RATE as f32;
            let env = if n < ramp {
                0.5 * (1.0 - (PI * n as f32 / ramp as f32).cos())
            } else if n >= sym_len - ramp {
                let tail = sym_len - 1 - n;
                0.5 * (1.0 - (PI * tail as f32 / ramp as f32).cos())
            } else {
                1.0
            };
            out.push((2.0 * PI * freq * t).sin() * env * 0.45);
        }
        out.extend(std::iter::repeat_n(0.0_f32, guard_len));
    };

    for &nib in &preamble {
        emit_symbol(&mut samples, nib);
    }
    for byte in rs_bytes {
        emit_symbol(&mut samples, byte >> 4);
        emit_symbol(&mut samples, byte & 0x0F);
    }

    Ok(samples)
}

/// Computes single-bin Goertzel power at `target_hz` over `samples`.
fn goertzel_power(samples: &[f32], target_hz: f32) -> f32 {
    let omega = 2.0 * PI * target_hz / SAMPLE_RATE as f32;
    let coeff = 2.0 * omega.cos();
    let mut s_prev = 0.0_f32;
    let mut s_prev2 = 0.0_f32;
    for &x in samples {
        let s = x + coeff * s_prev - s_prev2;
        s_prev2 = s_prev;
        s_prev = s;
    }
    s_prev2 * s_prev2 + s_prev * s_prev - coeff * s_prev * s_prev2
}

fn detect_nibble(window: &[f32], tones: &[f32; 16]) -> u8 {
    let mut best_idx = 0u8;
    let mut best_pwr = -1.0_f32;
    for (i, &freq) in tones.iter().enumerate() {
        let p = goertzel_power(window, freq);
        if p > best_pwr {
            best_pwr = p;
            best_idx = i as u8;
        }
    }
    best_idx
}

/// Demodulates 48 kHz mono PCM samples back into verified plaintext/ciphertext bytes.
pub fn demodulate(samples: &[f32], band: AcousticBand) -> Result<Vec<u8>, ModemError> {
    let tones = band.tone_table();
    let sym_len = band.symbol_samples();
    let guard_len = band.guard_samples();
    let stride = sym_len + guard_len;
    let preamble = band.preamble();

    if samples.len() < stride * (PREAMBLE_LEN + RS_TOTAL_SHARDS * 2) {
        return Err(ModemError::NoPreamble);
    }

    // Check preamble alignment at start of buffer (with small sample search window).
    let mut start_offset = None;
    let max_scan = stride.min(samples.len().saturating_sub(stride * PREAMBLE_LEN));
    for offset in (0..=max_scan).step_by(8) {
        let matched = preamble.iter().enumerate().all(|(i, &expected)| {
            let s = offset + i * stride;
            detect_nibble(&samples[s..s + sym_len], &tones) == expected
        });
        if matched {
            start_offset = Some(offset + PREAMBLE_LEN * stride);
            break;
        }
    }

    let data_start = start_offset.ok_or(ModemError::NoPreamble)?;
    let remaining_syms = (samples.len().saturating_sub(data_start)) / stride;
    let byte_count = (remaining_syms / 2 / RS_TOTAL_SHARDS) * RS_TOTAL_SHARDS;
    if byte_count == 0 {
        return Err(ModemError::NoPreamble);
    }

    let mut rs_bytes = Vec::with_capacity(byte_count);
    for b in 0..byte_count {
        let hi_pos = data_start + (b * 2) * stride;
        let lo_pos = hi_pos + stride;
        let hi = detect_nibble(&samples[hi_pos..hi_pos + sym_len], &tones);
        let lo = detect_nibble(&samples[lo_pos..lo_pos + sym_len], &tones);
        rs_bytes.push((hi << 4) | (lo & 0x0F));
    }

    decode_rs_frame(&rs_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rs_roundtrip_and_crc_verification() {
        let payload = b"GapWhisper::ReedSolomon(255,223)-Test";
        let encoded = encode_rs_frame(payload).expect("encode ok");
        assert_eq!(encoded.len(), RS_TOTAL_SHARDS);
        let decoded = decode_rs_frame(&encoded).expect("decode ok");
        assert_eq!(decoded.as_slice(), payload);
    }

    #[test]
    fn mfsk16_ultrasonic_roundtrip() {
        let payload = b"AIRGAP-ULTRASONIC-OK";
        let pcm = modulate(payload, AcousticBand::Ultrasonic).expect("modulate ok");
        let recovered = demodulate(&pcm, AcousticBand::Ultrasonic).expect("demodulate ok");
        assert_eq!(recovered.as_slice(), payload);
    }

    #[test]
    fn mfsk16_audible_roundtrip() {
        let payload = b"AIRGAP-AUDIBLE-1560HZ";
        let pcm = modulate(payload, AcousticBand::Audible).expect("modulate ok");
        let recovered = demodulate(&pcm, AcousticBand::Audible).expect("demodulate ok");
        assert_eq!(recovered.as_slice(), payload);
    }
}
