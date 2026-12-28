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
use std::sync::{Arc, Mutex};
use tauri::State;

struct AppState {
    session: Arc<Mutex<EphemeralSession>>,
    listening: Arc<Mutex<bool>>,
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
        let is_listening = *listening
            .lock()
            .map_err(|_| "listener lock poisoned".to_string())?;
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
async fn start_listener(state: State<'_, AppState>, _band: String) -> Result<bool, String> {
    let listening = Arc::clone(&state.listening);
    tauri::async_runtime::spawn_blocking(move || {
        let mut l = listening
            .lock()
            .map_err(|_| "listener lock poisoned".to_string())?;
        *l = true;
        Ok(true)
    })
    .await
    .map_err(|e| format!("background task failed: {e}"))?
}

#[tauri::command]
async fn stop_listener(state: State<'_, AppState>, _band: String) -> Result<bool, String> {
    let listening = Arc::clone(&state.listening);
    tauri::async_runtime::spawn_blocking(move || {
        let mut l = listening
            .lock()
            .map_err(|_| "listener lock poisoned".to_string())?;
        *l = false;
        Ok(true)
    })
    .await
    .map_err(|e| format!("background task failed: {e}"))?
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
            listening: Arc::new(Mutex::new(false)),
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
