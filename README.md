<div align="center">
  <img src="src-tauri/icons/128x128.png" alt="GapWhisper air-gapped acoustic data-transfer icon" width="84" height="84" />

  <h1>GapWhisper</h1>

  <p><strong>Air-gapped acoustic data-transfer desktop utility built with Rust and Tauri v2.</strong></p>

  <p>Transmit encrypted secrets—API keys, SSH shards, and <code>.pem</code> files up to 4 KB—between physically isolated computers over ultrasonic or audible sound waves, with zero Wi-Fi, Bluetooth, Ethernet, or USB drives.</p>

  <p>
    <img src="https://img.shields.io/badge/platform-Windows%2010%20%2F%2011%20%7C%20Cross--Platform-0078D6?style=flat-square" alt="Platform Windows 10/11 and Cross-Platform" />
    <img src="https://img.shields.io/badge/built%20with-Tauri%20v2%20%2B%20Rust-24C8D8?style=flat-square" alt="Built with Tauri v2 and Rust" />
    <img src="https://img.shields.io/badge/encryption-X25519%20%2B%20AES--256--GCM-10B981?style=flat-square" alt="Encryption X25519 and AES-256-GCM" />
    <img src="https://img.shields.io/badge/network%20access-None%20(Air--Gapped)-7C3AED?style=flat-square" alt="Zero Network Access" />
  </p>
</div>

---

## Overview

**GapWhisper** is an open-source, zero-network desktop utility created by **Faran (`Cipher-Faran`)** for transferring small cryptographic secrets across an air gap using speakers and microphones. Built with a **Rust** security and DSP backend (**Tauri v2**) and a zero-framework **HTML/CSS/Vanilla JS** interface, GapWhisper encrypts every payload with ephemeral **X25519 ECDH** and **AES-256-GCM**, wraps ciphertext in **Reed-Solomon `(255, 223)`** forward error correction, and modulates frames using **MFSK-16** over either near-ultrasonic (`18.2–21.4 kHz`) or audible (`1560 Hz`) sound waves.

Unlike USB-based secret transfers that risk malware propagation or BadUSB attacks, GapWhisper operates strictly over one-way sound waves and enforces a strict Tauri v2 Content Security Policy (`default-src 'self'; connect-src 'none'`) with zero HTTP, WebSocket, or shell permissions.

---

## Key Features

- **Ephemeral Authenticated Encryption:** Per-session **X25519 ECDH** key exchange, **HKDF-SHA256** derivation, and **AES-256-GCM** encryption with Forward Secrecy.
- **Anti-Replay Protection:** Authenticated headers (AAD) embed a 96-bit CSPRNG nonce, monotonic counter, and strict 15-second freshness window checked against an in-memory LRU nonce cache.
- **Acoustic MFSK-16 Modem + FEC:** Modulates payloads up to `4096 bytes` with **Reed-Solomon `(255, 223)`** error correction, CRC-32 integrity checks, Hann-windowed edges, and reverberation guard intervals.
- **Two Acoustic Bands:** Switch cleanly between **Ultrasonic** (silent near-ultrasonic transfer) and **Audible** (constant `1560 Hz` carrier strictly during transmission, cutting off immediately at `100%`).
- **Offline `.WAV` Capsules:** Export and import bounded 16-bit mono PCM `.WAV` files (`48 kHz`, max `2 MB`) verified with **SHA-256** digests.
- **30-Second Auto-Wipe Ephemeral Vault:** Decrypted secrets reside in page-locked memory (`VirtualLock` on Windows / `mlock` on Unix) wrapped with `ZeroizeOnDrop` and automatically scrub after the configured timeout (`15s`, `30s`, or `60s`).
- **Sentinel Acoustic IDS:** Passive `rustfft` monitor scanning `18.0–22.0 kHz` on microphone input to detect unauthorized covert ultrasonic beacons.
- **Collapsible Pro Mode:** Hidden by default; expands to provide manual carrier profile, Reed-Solomon ECC toggle, ephemeral key rotation, and vault wipe timer controls—automatically resetting to secure defaults when toggled off.
- **Light & Dark Themes:** Smooth cross-fading Light (`#F5F7FA`) and Dark (`#080C16`) modes with a 60 FPS jagged PCM oscillograph.

---

## Architecture

```mermaid
flowchart LR
    subgraph UI["Zero-Network WebView (HTML/CSS/JS)"]
        A["Send / Receive / Sentinel"]
        B["Ephemeral Auto-Wipe Vault"]
        C["60 FPS PCM Oscillograph"]
    end

    subgraph IPC["Tauri v2 Async IPC (connect-src 'none')"]
        D["main.rs (spawn_blocking)"]
    end

    subgraph Core["Rust DSP & Security Core"]
        E["crypto.rs<br/>X25519 + AES-256-GCM<br/>Nonce Cache + ZeroizeOnDrop"]
        F["modem.rs<br/>MFSK-16 + RS(255,223)<br/>CRC-32 Framing"]
        G["audio_io.rs<br/>cpal Mic + Bounded .WAV<br/>SHA-256 Verification"]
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

## Security & Threat Model Matrix

| # | Threat Vector | Mitigation | Module |
|---|---|---|---|
| 1 | **Passive Acoustic Eavesdropping** | Ephemeral **X25519 ECDH** + **HKDF-SHA256** + **AES-256-GCM** provide confidentiality and forward secrecy even if audio is recorded. | `src-tauri/src/crypto.rs` |
| 2 | **Acoustic Replay & Injection** | Authenticated header (AAD) embeds a 96-bit CSPRNG nonce, monotonic counter, and strict 15-second freshness window checked via an LRU `NonceCache`. | `src-tauri/src/crypto.rs` |
| 3 | **Jamming, Noise & Reverberation** | **Reed-Solomon `(255, 223)`** error correction, CRC-32 integrity trailer, Hann-windowed symbols, and guard intervals reject corrupted frames before decryption. | `src-tauri/src/modem.rs` |
| 4 | **RAM Dump & Swap Leakage** | `SecretBuffer` uses `Zeroize` + `ZeroizeOnDrop` with OS memory locking (`VirtualLock` / `mlock`) and timed RAM scrubbing in the Receive Vault. | `src-tauri/src/crypto.rs` |
| 5 | **Covert Ultrasonic Malware Exfiltration** | **Sentinel IDS** scans `18.0–22.0 kHz` using `rustfft` and flags anomalous energy spikes above `-36 dBFS`. | `src-tauri/src/sentinel.rs` |
| 6 | **WebView / XSS Network Egress** | Strict Tauri v2 CSP (`default-src 'self'; connect-src 'none'; object-src 'none'; frame-src 'none'`) and `core:default`-only capability eliminate network, shell, and arbitrary filesystem access. | `src-tauri/tauri.conf.json` |
| 7 | **Malformed `.WAV` Parser Exploits** | Bounded RIFF/WAVE validation via `hound` enforces mono 16-bit PCM @ `48 kHz`, max file size `2 MB`, and max payload `4096 bytes`. | `src-tauri/src/audio_io.rs` |

See [SECURITY.md](SECURITY.md) for responsible disclosure guidance.

---

## Project Layout

```text
GapWhisper/
├── src/
│   ├── index.html          # Main shell: two-row nav, Send/Receive/Sentinel, Pro Mode drawer, 150px stage
│   ├── styles.css          # Light & Dark themes, sliding pill transitions, card hover effects
│   └── app.js              # Tauri IPC bridge, event listeners, Web Audio 1560 Hz carrier, oscillograph
├── src-tauri/
│   ├── Cargo.toml          # Rust dependencies and compact release profile
│   ├── tauri.conf.json     # Strict air-gapped CSP and cross-platform bundle icons
│   ├── capabilities/       # Zero-network Tauri v2 capability definitions
│   ├── icons/              # Unified desktop icons (ICO, ICNS, PNG)
│   └── src/
│       ├── main.rs         # Async Tauri v2 commands and live mic listener thread
│       ├── crypto.rs       # X25519 ECDH, AES-256-GCM, anti-replay cache, ZeroizeOnDrop
│       ├── modem.rs        # MFSK-16 modulator/demodulator and Reed-Solomon (255,223)
│       ├── audio_io.rs     # cpal mic capture and bounded .WAV capsule export/import
│       └── sentinel.rs     # Passive ultrasonic FFT intrusion detection system
├── CITATION.cff            # Citation metadata for research & reference
├── SECURITY.md             # Vulnerability reporting and threat-model summary
└── README.md
```

---

## Windows Build & Run

### Prerequisites
- **Rust** (`rustup` / `cargo` ≥ 1.77)
- **Node.js & npm** (for `@tauri-apps/cli`)
- **Microsoft Edge WebView2** (pre-installed on Windows 11)
- **C++ Build Tools** (MSVC or MinGW-w64)

### Development
```powershell
npm install
npx tauri dev
```

### Unit Tests (Crypto, Modem, `.WAV`, Sentinel)
```powershell
cargo test --manifest-path src-tauri/Cargo.toml
```

### Production Build
```powershell
npx tauri build
```

---

## Frequently Asked Questions

### What is GapWhisper used for?
GapWhisper transfers small sensitive payloads—API keys, SSH shards, recovery tokens, and `.pem` files up to `4096 bytes`—between two air-gapped computers using sound waves instead of USB drives or network connections.

### Does GapWhisper make any internet or network requests?
No. GapWhisper enforces `default-src 'self'; connect-src 'none'` in `tauri.conf.json` and grants only `core:default` in `src-tauri/capabilities/default.json`. Even external font CDNs are excluded so there is zero network egress.

### What happens if someone records the audio in the room?
Every packet is encrypted with ephemeral **X25519 ECDH** and **AES-256-GCM** using a fresh 96-bit nonce and a 15-second timestamp freshness window. Recorded ciphertext cannot be decrypted without the ephemeral private key and cannot be replayed once seen by the receiver's LRU nonce cache.

### What is the difference between Ultrasonic and Audible mode?
**Ultrasonic mode** uses the `18.2–21.4 kHz` band so transfers remain silent to most listeners and plays no browser preview sound. **Audible mode** uses lower frequencies for longer range or basic laptop speakers and plays a steady `1560 Hz` carrier strictly during transmission (`1%–99%`), fading out immediately at `100%` with no completion chime.

### How does the Pro Mode drawer protect against misconfiguration?
`Pro Mode` starts **OFF** by default so the workspace stays minimal. When you toggle `Pro Mode` **OFF** after adjusting carrier profile, Reed-Solomon ECC, or the Auto-Wipe timer, all manual overrides immediately reset to their secure factory defaults (`Standard 18.2–21.4 kHz`, ECC `ENABLED`, Auto-Wipe `30s`).

### Can I transfer secrets offline without live speakers and microphones?
Yes. Use **Export .WAV** on the sender machine to create a bounded 16-bit mono PCM `.WAV` capsule (`48 kHz`) with a **SHA-256** digest, and decode it using **Import .WAV** on the receiver.

---

## More Open-Source Tools by Cipher-Faran

- **[GapWhisper](https://github.com/Cipher-Faran/GapWhisper)** — Air-gapped acoustic data-transfer desktop utility (X25519 + AES-256-GCM over ultrasonic/audible sound)
- **[ZyphClip](https://github.com/Cipher-Faran/ZyphClip)** — Lightweight Rust & Tauri desktop clipboard manager with privacy vault & tracking-link warnings
- **[Vivex](https://github.com/Cipher-Faran/Vivex)** — Low-end-friendly university viva preparation studio with offline mode & dual-API question generation
- **[TalonBar](https://github.com/Cipher-Faran/TalonBar)** — Fast, minimalist desktop utility & quick-action bar for low-resource Windows workflows

---

## License

MIT License — see the repository owner [Cipher-Faran](https://github.com/Cipher-Faran) for details.
