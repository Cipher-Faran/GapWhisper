# GapWhisper

**Air-Gapped Acoustic Data-Transfer Utility** — built with **Tauri v2 (Rust backend)** and a **zero-framework HTML/CSS/Vanilla JS frontend**.

GapWhisper transmits encrypted secrets (API keys, SSH shards, `.pem` files up to **4 KB**) between physically isolated machines using sound waves—without Wi-Fi, Bluetooth, Ethernet, or USB drives.

---

## Architecture

```mermaid
flowchart LR
    subgraph UI["Frontend (Zero-Net WebView)"]
        A["Send / Receive / Sentinel UI"]
        B["30s Auto-Wipe Vault"]
        C["60 FPS PCM Oscillograph"]
    end

    subgraph IPC["Tauri v2 IPC (default-src 'self', connect-src 'none')"]
        D["main.rs Command Handlers"]
    end

    subgraph Core["Rust Security & DSP Core"]
        E["crypto.rs<br/>X25519 + AES-256-GCM<br/>Nonce Cache + ZeroizeOnDrop"]
        F["modem.rs<br/>MFSK-16 + RS(255,223)<br/>CRC-32 Framing"]
        G["audio_io.rs<br/>cpal Streams + Bounded .WAV<br/>SHA-256 Digest"]
        H["sentinel.rs<br/>rustfft 18–22 kHz IDS"]
    end

    A <--> D
    B <--> D
    D <--> E
    D <--> F
    D <--> G
    D <--> H
    F <--> G
```

---

## Modular Folder Structure

```text
GapWhisper/
├── src/
│   ├── index.html          # Two-row navigation, Send/Receive/Sentinel workspaces, Pro drawer, 150px stage
│   ├── styles.css          # Light (#F5F7FA) & Dark (#080C16) themes, cyan-to-violet gradient accents
│   └── app.js              # Tauri invoke() IPC bridge, Web Audio preview, 30s Auto-Wipe, PCM oscillograph
├── src-tauri/
│   ├── Cargo.toml          # Rust dependencies (x25519-dalek, aes-gcm, reed-solomon-erasure, cpal, hound, rustfft, zeroize)
│   ├── build.rs            # Tauri v2 build script
│   ├── tauri.conf.json     # Strict air-gapped CSP (connect-src 'none') & minimal app config
│   ├── capabilities/
│   │   └── default.json    # Zero-network capability (core:default only)
│   ├── icons/              # 256×256 cyan-to-violet acoustic squircle icons (PNG + ICO)
│   └── src/
│       ├── main.rs         # Tauri v2 command handlers
│       ├── crypto.rs       # X25519 ECDH, HKDF-SHA256, AES-256-GCM, LRU nonce cache, VirtualLock/mlock + ZeroizeOnDrop
│       ├── modem.rs        # MFSK-16 modulator/demodulator with Reed-Solomon (255,223) + CRC-32
│       ├── audio_io.rs     # cpal real-time audio I/O & bounded 16-bit PCM .WAV capsule export/import
│       └── sentinel.rs     # Passive ultrasonic IDS (18.0–22.0 kHz FFT monitor)
└── README.md
```

---

## Cybersecurity Threat Model & Concrete Mitigations

| # | Threat Vector | Engineering Solution | Module |
|---|---|---|---|
| 1 | **Passive Acoustic Eavesdropping** (room mic / phone recording) | Ephemeral **X25519 ECDH** per session + **HKDF-SHA256** + **AES-256-GCM** authenticated encryption providing Forward Secrecy. | `src-tauri/src/crypto.rs` |
| 2 | **Acoustic Replay & Injection** | Authenticated header (AAD) embeds a **96-bit CSPRNG nonce**, monotonic session counter, and strict **15-second freshness window**. Bounded LRU `NonceCache` drops replayed packets prior to decryption. | `src-tauri/src/crypto.rs` |
| 3 | **Packet Corruption / Jamming / Reverb** | **Reed-Solomon (255, 223)** forward error correction + **CRC-32** integrity trailer + guard intervals between MFSK-16 symbols (`18.2–21.2 kHz` ultrasonic / `1260–1860 Hz` audible). | `src-tauri/src/modem.rs` |
| 4 | **Cold-Boot / RAM Dump / Swap Leakage** | `SecretBuffer` implements `Zeroize` + `ZeroizeOnDrop` with OS memory page locking (`VirtualLock` on Windows, `mlock` on Unix). Vault auto-wipes after 30 seconds or manually via **Wipe Now**. | `src-tauri/src/crypto.rs` |
| 5 | **Covert Malware Ultrasonic Exfiltration** | Passive **Sentinel IDS** runs a Hann-windowed `rustfft` spectrum sweep across `18.0–22.0 kHz` at `48 kHz` and flags anomalous spikes above `-36 dBFS`. | `src-tauri/src/sentinel.rs` |
| 6 | **Compromised WebView / XSS Egress** | Strict Tauri v2 CSP (`default-src 'self'; connect-src 'none'; object-src 'none'; frame-src 'none'`) and capability (`core:default` only) eliminate HTTP/WebSocket/shell/arbitrary-FS access. | `src-tauri/tauri.conf.json`, `capabilities/default.json` |
| 7 | **Malformed `.WAV` Parser Exploits / DoS** | Strict RIFF/WAVE header validation via `hound` enforcing mono 16-bit PCM @ `48 kHz`, max `.WAV` size **2 MB**, max payload **4096 bytes**, and SHA-256 verification before DSP allocation. | `src-tauri/src/audio_io.rs` |

---

## Windows Build Instructions

### Prerequisites
- **Rust toolchain** (`rustup` / `cargo` ≥ 1.77)
- **WebView2 Runtime** (pre-installed on Windows 11)
- **Visual Studio C++ Build Tools** (MSVC)
- **Tauri v2 CLI**:
  ```powershell
  cargo install tauri-cli --version "^2" --locked
  ```

### Run in Development
```powershell
cargo tauri dev
```

### Run Rust Unit Tests (Crypto, Modem, .WAV, Sentinel)
```powershell
cd src-tauri
cargo test
```

### Build Production Installer
```powershell
cargo tauri build
```
Outputs the compact native executable and installer under `src-tauri/target/release/bundle/`.

---

## Commit Milestones
1. `chore(init)`: scaffold Tauri v2 + Rust workspace and security-hardened `tauri.conf.json`
2. `feat(ui)`: add two-row navigation, Pro Mode drawer, Light/Dark themes, and 150px PCM oscillograph
3. `feat(crypto)`: implement X25519 ECDH, AES-256-GCM, anti-replay nonce cache, and `ZeroizeOnDrop` RAM wipe
4. `feat(modem)`: add MFSK-16 modulator/demodulator with Reed-Solomon (255,223) ECC
5. `feat(audio)`: wire `cpal` live audio I/O and bounded 16-bit PCM `.WAV` capsule export/import
6. `feat(sentinel)`: add background ultrasonic acoustic IDS scanner and alert feed
7. `docs(readme)`: add architecture diagram, threat model matrix, and Windows build instructions
