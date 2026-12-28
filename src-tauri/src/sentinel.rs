//! Passive ultrasonic acoustic Intrusion Detection System (IDS) using `rustfft`.
//!
//! Scans the near-ultrasonic `18.0–22.0 kHz` band at 48 kHz to flag unauthorized
//! covert beacons or background ultrasonic transmitters while GapWhisper is idle.

use crate::modem::SAMPLE_RATE;
use rustfft::{num_complex::Complex, FftPlanner};
use serde::Serialize;
use std::f32::consts::PI;

pub const ULTRA_LOW_HZ: f32 = 18_000.0;
pub const ULTRA_HIGH_HZ: f32 = 22_000.0;
pub const FFT_SIZE: usize = 2048;
/// Alert threshold (dBFS) for anomalous ultrasonic energy spikes.
pub const ALERT_THRESHOLD_DBFS: f32 = -36.0;

#[derive(Debug, Clone, Serialize)]
pub struct SentinelReport {
    pub threat_detected: bool,
    pub peak_hz: f32,
    pub peak_dbfs: f32,
    pub band_low_hz: f32,
    pub band_high_hz: f32,
    pub source: &'static str,
}

/// Performs a Hann-windowed FFT over `samples` (mono, 48 kHz) and reports the
/// peak frequency and magnitude in the `18.0–22.0 kHz` ultrasonic band.
pub fn analyze_ultrasonic_band(samples: &[f32], source: &'static str) -> SentinelReport {
    if samples.len() < 64 {
        return SentinelReport {
            threat_detected: false,
            peak_hz: 0.0,
            peak_dbfs: -96.0,
            band_low_hz: ULTRA_LOW_HZ,
            band_high_hz: ULTRA_HIGH_HZ,
            source,
        };
    }

    let n = FFT_SIZE;
    let mut buffer = vec![Complex::new(0.0_f32, 0.0_f32); n];
    let copy_len = samples.len().min(n);

    for (i, &s) in samples.iter().take(copy_len).enumerate() {
        let hann = 0.5 * (1.0 - (2.0 * PI * i as f32 / (copy_len as f32)).cos());
        buffer[i] = Complex::new(s * hann, 0.0);
    }

    let mut planner = FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(n);
    fft.process(&mut buffer);

    let bin_hz = SAMPLE_RATE as f32 / n as f32;
    let low_bin = (ULTRA_LOW_HZ / bin_hz).floor() as usize;
    let high_bin = (ULTRA_HIGH_HZ / bin_hz).ceil() as usize;
    let norm = (copy_len as f32 * 0.5).max(1.0);

    let mut peak_mag = 0.0_f32;
    let mut peak_hz = ULTRA_LOW_HZ;

    for (bin, c) in buffer
        .iter()
        .enumerate()
        .take(high_bin.min(n / 2))
        .skip(low_bin)
    {
        let mag = c.norm() / norm;
        if mag > peak_mag {
            peak_mag = mag;
            peak_hz = bin as f32 * bin_hz;
        }
    }

    let peak_dbfs = if peak_mag > 1e-6 {
        20.0 * peak_mag.log10()
    } else {
        -96.0
    };

    SentinelReport {
        threat_detected: peak_dbfs >= ALERT_THRESHOLD_DBFS,
        peak_hz,
        peak_dbfs,
        band_low_hz: ULTRA_LOW_HZ,
        band_high_hz: ULTRA_HIGH_HZ,
        source,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_silence_reports_no_threat() {
        let silence = vec![0.0_f32; FFT_SIZE];
        let report = analyze_ultrasonic_band(&silence, "test");
        assert!(!report.threat_detected);
        assert!(report.peak_dbfs <= -90.0);
    }

    #[test]
    fn rogue_19_5khz_beacon_triggers_alert() {
        let beacon: Vec<f32> = (0..FFT_SIZE)
            .map(|i| (2.0 * PI * 19_500.0 * i as f32 / SAMPLE_RATE as f32).sin() * 0.4)
            .collect();
        let report = analyze_ultrasonic_band(&beacon, "test");
        assert!(report.threat_detected);
        assert!((report.peak_hz - 19_500.0).abs() < 60.0);
    }

    #[test]
    fn audible_1khz_tone_is_ignored() {
        let audible: Vec<f32> = (0..FFT_SIZE)
            .map(|i| (2.0 * PI * 1_000.0 * i as f32 / SAMPLE_RATE as f32).sin() * 0.5)
            .collect();
        let report = analyze_ultrasonic_band(&audible, "test");
        assert!(!report.threat_detected);
    }
}
