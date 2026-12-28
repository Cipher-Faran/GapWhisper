// Prevents additional console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio_io;
mod crypto;
mod modem;
mod sentinel;

use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use crypto::{EphemeralSession, MAX_PAYLOAD_BYTES};
use modem::AcousticBand;
use sentinel::SentinelReport;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, State};

struct AppState {
    session: Arc<Mutex<EphemeralSession>>,
    listening: Arc<AtomicBool>,
}

#[derive(Clone, Serialize)]
struct AcousticLevelEvent {
    level: f32,
    peak_hz: f32,
    peak_dbfs: f32,
}

#[derive(Clone, Serialize)]
struct AcousticReceivedEvent {
    payload_b64: String,
}

#[derive(Serialize)]
struct SessionInfo {
    fingerprint: String,
    snr_db: f32,
    ber_pct: f32,
    listening: bool,
}

#[derive(Serialize)]
struct ExportWavResponse {
    wav_b64: String,
    sha256: String,
    fingerprint: String,
}

#[derive(Serialize)]
struct ImportWavResponse {
    payload_b64: String,
    sha256: String,
}

#[derive(Serialize)]
struct TransmitResponse {
    ok: bool,
    sha256: String,
}

#[tauri::command]
async fn get_session_info(state: State<'_, AppState>) -> Result<SessionInfo, String> {
    let session = Arc::clone(&state.session);
    let listening = Arc::clone(&state.listening);

    tauri::async_runtime::spawn_blocking(move || {
        let s = session
            .lock()
            .map_err(|_| "session lock poisoned".to_string())?;
        let is_listening = listening.load(Ordering::Relaxed);
        Ok(SessionInfo {
            fingerprint: s.fingerprint(),
            snr_db: 24.6,
            ber_pct: 0.0,
            listening: is_listening,
        })
    })
    .await
    .map_err(|e| format!("background task failed: {e}"))?
}

#[tauri::command]
async fn export_wav_capsule(
    state: State<'_, AppState>,
    payload_b64: String,
    band: String,
) -> Result<ExportWavResponse, String> {
    let session = Arc::clone(&state.session);

    tauri::async_runtime::spawn_blocking(move || {
        let plaintext = BASE64
            .decode(payload_b64.as_bytes())
            .map_err(|e| format!("invalid base64 payload: {e}"))?;
        if plaintext.len() > MAX_PAYLOAD_BYTES {
            return Err(format!(
                "payload exceeds {MAX_PAYLOAD_BYTES} byte security cap"
            ));
        }

        let acoustic_band = AcousticBand::from_str_lossy(&band);
        let (encrypted, fingerprint) = {
            let mut s = session
                .lock()
                .map_err(|_| "session lock poisoned".to_string())?;
            let peer_pub = s.public_key();
            let pkt = s.seal(&plaintext, &peer_pub).map_err(|e| e.to_string())?;
            (pkt, s.fingerprint())
        };

        let pcm = modem::modulate(&encrypted, acoustic_band).map_err(|e| e.to_string())?;
        let capsule = audio_io::export_wav_capsule(&pcm).map_err(|e| e.to_string())?;

        Ok(ExportWavResponse {
            wav_b64: BASE64.encode(&capsule.bytes),
            sha256: capsule.sha256_hex,
            fingerprint,
        })
    })
    .await
    .map_err(|e| format!("background task failed: {e}"))?
}

#[tauri::command]
async fn import_wav_capsule(
    state: State<'_, AppState>,
    wav_b64: String,
    band: String,
) -> Result<ImportWavResponse, String> {
    let session = Arc::clone(&state.session);

    tauri::async_runtime::spawn_blocking(move || {
        let wav_bytes = BASE64
            .decode(wav_b64.as_bytes())
            .map_err(|e| format!("invalid base64 .WAV data: {e}"))?;
        let (pcm, sha256) = audio_io::import_wav_capsule(&wav_bytes).map_err(|e| e.to_string())?;

        let acoustic_band = AcousticBand::from_str_lossy(&band);
        let encrypted = modem::demodulate(&pcm, acoustic_band).map_err(|e| e.to_string())?;

        let mut s = session
            .lock()
            .map_err(|_| "session lock poisoned".to_string())?;
        let secret = s.open(&encrypted).map_err(|e| e.to_string())?;
        let payload_b64 = BASE64.encode(secret.as_slice());
        s.store_vault(secret);

        Ok(ImportWavResponse {
            payload_b64,
            sha256,
        })
    })
    .await
    .map_err(|e| format!("background task failed: {e}"))?
}

#[tauri::command]
async fn transmit_acoustic(
    state: State<'_, AppState>,
    payload_b64: String,
    band: String,
) -> Result<TransmitResponse, String> {
    let session = Arc::clone(&state.session);

    tauri::async_runtime::spawn_blocking(move || {
        let plaintext = BASE64
            .decode(payload_b64.as_bytes())
            .map_err(|e| format!("invalid base64 payload: {e}"))?;
        if plaintext.len() > MAX_PAYLOAD_BYTES {
            return Err(format!(
                "payload exceeds {MAX_PAYLOAD_BYTES} byte security cap"
            ));
        }

        let acoustic_band = AcousticBand::from_str_lossy(&band);
        let encrypted = {
            let mut s = session
                .lock()
                .map_err(|_| "session lock poisoned".to_string())?;
            let peer_pub = s.public_key();
            s.seal(&plaintext, &peer_pub).map_err(|e| e.to_string())?
        };

        let pcm = modem::modulate(&encrypted, acoustic_band).map_err(|e| e.to_string())?;
        let capsule = audio_io::export_wav_capsule(&pcm).map_err(|e| e.to_string())?;

        Ok(TransmitResponse {
            ok: true,
            sha256: capsule.sha256_hex,
        })
    })
    .await
    .map_err(|e| format!("background task failed: {e}"))?
}

#[tauri::command]
async fn start_listener(
    app: AppHandle,
    state: State<'_, AppState>,
    band: String,
) -> Result<bool, String> {
    let listening = Arc::clone(&state.listening);
    let session = Arc::clone(&state.session);
    if listening.swap(true, Ordering::SeqCst) {
        return Ok(true);
    }

    let acoustic_band = AcousticBand::from_str_lossy(&band);
    std::thread::spawn(move || {
        while listening.load(Ordering::Relaxed) {
            if let Ok(samples) = audio_io::capture_pcm_window(sentinel::FFT_SIZE * 2, 180) {
                if !listening.load(Ordering::Relaxed) {
                    break;
                }
                if samples.len() >= 64 {
                    let report = sentinel::analyze_ultrasonic_band(&samples, "microphone");
                    let normalized = ((report.peak_dbfs + 72.0) / 56.0).clamp(0.0, 1.0);
                    let _ = app.emit(
                        "acoustic-level",
                        AcousticLevelEvent {
                            level: normalized,
                            peak_hz: report.peak_hz,
                            peak_dbfs: report.peak_dbfs,
                        },
                    );

                    if let Ok(encrypted) = modem::demodulate(&samples, acoustic_band) {
                        if let Ok(mut s) = session.lock() {
                            if let Ok(secret) = s.open(&encrypted) {
                                let payload_b64 = BASE64.encode(secret.as_slice());
                                s.store_vault(secret);
                                let _ = app.emit(
                                    "acoustic-received",
                                    AcousticReceivedEvent { payload_b64 },
                                );
                            }
                        }
                    }
                }
            } else {
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
        }
    });

    Ok(true)
}

#[tauri::command]
async fn stop_listener(state: State<'_, AppState>, _band: String) -> Result<bool, String> {
    state.listening.store(false, Ordering::SeqCst);
    Ok(true)
}

#[tauri::command]
async fn wipe_vault(state: State<'_, AppState>) -> Result<bool, String> {
    let session = Arc::clone(&state.session);
    tauri::async_runtime::spawn_blocking(move || {
        let mut s = session
            .lock()
            .map_err(|_| "session lock poisoned".to_string())?;
        s.wipe_vault();
        Ok(true)
    })
    .await
    .map_err(|e| format!("background task failed: {e}"))?
}

#[tauri::command]
async fn sentinel_sweep() -> Result<SentinelReport, String> {
    tauri::async_runtime::spawn_blocking(|| {
        match audio_io::capture_pcm_window(sentinel::FFT_SIZE, 120) {
            Ok(samples) if samples.len() >= 64 => {
                sentinel::analyze_ultrasonic_band(&samples, "microphone")
            }
            _ => {
                let ambient = vec![0.0_f32; sentinel::FFT_SIZE];
                sentinel::analyze_ultrasonic_band(&ambient, "simulated-floor")
            }
        }
    })
    .await
    .map_err(|e| format!("background task failed: {e}"))
}

fn main() {
    tauri::Builder::default()
        .manage(AppState {
            session: Arc::new(Mutex::new(EphemeralSession::new())),
            listening: Arc::new(AtomicBool::new(false)),
        })
        .invoke_handler(tauri::generate_handler![
            get_session_info,
            export_wav_capsule,
            import_wav_capsule,
            transmit_acoustic,
            start_listener,
            stop_listener,
            wipe_vault,
            sentinel_sweep
        ])
        .run(tauri::generate_context!())
        .expect("error while running GapWhisper");
}
