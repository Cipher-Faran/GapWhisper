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
use std::sync::Mutex;
use tauri::State;

struct AppState {
    session: Mutex<EphemeralSession>,
    listening: Mutex<bool>,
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
fn get_session_info(state: State<'_, AppState>) -> Result<SessionInfo, String> {
    let session = state
        .session
        .lock()
        .map_err(|_| "session lock poisoned".to_string())?;
    let listening = *state
        .listening
        .lock()
        .map_err(|_| "listener lock poisoned".to_string())?;
    Ok(SessionInfo {
        fingerprint: session.fingerprint(),
        snr_db: 24.6,
        ber_pct: 0.0,
        listening,
    })
}

#[tauri::command]
fn export_wav_capsule(
    state: State<'_, AppState>,
    payload_b64: String,
    band: String,
) -> Result<ExportWavResponse, String> {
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
        let mut session = state
            .session
            .lock()
            .map_err(|_| "session lock poisoned".to_string())?;
        let peer_pub = session.public_key();
        let pkt = session
            .seal(&plaintext, &peer_pub)
            .map_err(|e| e.to_string())?;
        (pkt, session.fingerprint())
    };

    let pcm = modem::modulate(&encrypted, acoustic_band).map_err(|e| e.to_string())?;
    let capsule = audio_io::export_wav_capsule(&pcm).map_err(|e| e.to_string())?;

    Ok(ExportWavResponse {
        wav_b64: BASE64.encode(&capsule.bytes),
        sha256: capsule.sha256_hex,
        fingerprint,
    })
}

#[tauri::command]
fn import_wav_capsule(
    state: State<'_, AppState>,
    wav_b64: String,
    band: String,
) -> Result<ImportWavResponse, String> {
    let wav_bytes = BASE64
        .decode(wav_b64.as_bytes())
        .map_err(|e| format!("invalid base64 .WAV data: {e}"))?;
    let (pcm, sha256) = audio_io::import_wav_capsule(&wav_bytes).map_err(|e| e.to_string())?;

    let acoustic_band = AcousticBand::from_str_lossy(&band);
    let encrypted = modem::demodulate(&pcm, acoustic_band).map_err(|e| e.to_string())?;

    let mut session = state
        .session
        .lock()
        .map_err(|_| "session lock poisoned".to_string())?;
    let secret = session.open(&encrypted).map_err(|e| e.to_string())?;
    let payload_b64 = BASE64.encode(secret.as_slice());
    session.store_vault(secret);

    Ok(ImportWavResponse {
        payload_b64,
        sha256,
    })
}

#[tauri::command]
fn transmit_acoustic(
    state: State<'_, AppState>,
    payload_b64: String,
    band: String,
) -> Result<TransmitResponse, String> {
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
        let mut session = state
            .session
            .lock()
            .map_err(|_| "session lock poisoned".to_string())?;
        let peer_pub = session.public_key();
        session
            .seal(&plaintext, &peer_pub)
            .map_err(|e| e.to_string())?
    };

    let pcm = modem::modulate(&encrypted, acoustic_band).map_err(|e| e.to_string())?;
    let capsule = audio_io::export_wav_capsule(&pcm).map_err(|e| e.to_string())?;

    // Best-effort live playback on default output device.
    let _ = audio_io::play_pcm_blocking(pcm);

    Ok(TransmitResponse {
        ok: true,
        sha256: capsule.sha256_hex,
    })
}

#[tauri::command]
fn start_listener(state: State<'_, AppState>, _band: String) -> Result<bool, String> {
    let mut listening = state
        .listening
        .lock()
        .map_err(|_| "listener lock poisoned".to_string())?;
    *listening = true;
    Ok(true)
}

#[tauri::command]
fn stop_listener(state: State<'_, AppState>, _band: String) -> Result<bool, String> {
    let mut listening = state
        .listening
        .lock()
        .map_err(|_| "listener lock poisoned".to_string())?;
    *listening = false;
    Ok(true)
}

#[tauri::command]
fn wipe_vault(state: State<'_, AppState>) -> Result<bool, String> {
    let mut session = state
        .session
        .lock()
        .map_err(|_| "session lock poisoned".to_string())?;
    session.wipe_vault();
    Ok(true)
}

#[tauri::command]
fn sentinel_sweep() -> SentinelReport {
    match audio_io::capture_pcm_window(sentinel::FFT_SIZE, 120) {
        Ok(samples) if samples.len() >= 64 => {
            sentinel::analyze_ultrasonic_band(&samples, "microphone")
        }
        _ => {
            let ambient = vec![0.0_f32; sentinel::FFT_SIZE];
            sentinel::analyze_ultrasonic_band(&ambient, "simulated-floor")
        }
    }
}

fn main() {
    tauri::Builder::default()
        .manage(AppState {
            session: Mutex::new(EphemeralSession::new()),
            listening: Mutex::new(false),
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
