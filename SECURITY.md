# Security Policy

## Reporting a Vulnerability

If you discover a security vulnerability in **GapWhisper**, please report it responsibly through GitHub Security Advisories or by opening a minimal issue in [Cipher-Faran/GapWhisper](https://github.com/Cipher-Faran/GapWhisper/issues) without posting exploit payloads publicly.

## Security Model Summary

GapWhisper is designed for **air-gapped secret transfer up to 4096 bytes** and enforces defense in depth:

- **Confidentiality & Forward Secrecy:** Ephemeral **X25519 ECDH** + **HKDF-SHA256** + **AES-256-GCM** per session.
- **Anti-Replay:** Authenticated header (AAD) with 96-bit CSPRNG nonce, monotonic counter, 15-second timestamp window, and bounded in-memory LRU nonce cache.
- **Memory Protection:** Decrypted vault secrets are wrapped in `SecretBuffer` with `Zeroize`, `ZeroizeOnDrop`, and best-effort OS page locking (`VirtualLock` on Windows, `mlock` on Unix).
- **Parser Safety:** `.WAV` capsule decoding validates RIFF/WAVE headers strictly (`16-bit mono PCM @ 48 kHz`, max `2 MB`).
- **Zero Network Egress:** Tauri v2 CSP enforces `default-src 'self'; connect-src 'none'` and capabilities grant `core:default` only.
- **Passive Acoustic Monitoring:** Sentinel IDS scans `18.0–22.0 kHz` via `rustfft` for anomalous ultrasonic spikes.

## Known Limitations

- Prebuilt Windows binaries are currently unsigned; verify source builds locally before high-assurance use.
- Acoustic transmission security depends on keeping the physical endpoints free of OS-level compromise.
