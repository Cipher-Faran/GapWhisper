//! Ephemeral X25519 ECDH + AES-256-GCM encryption, anti-replay nonce cache,
//! and ZeroizeOnDrop + VirtualLock/mlock memory protection for GapWhisper.

use aes_gcm::{
    aead::{Aead, KeyInit, Payload},
    Aes256Gcm, Nonce,
};
use hkdf::Hkdf;
use rand::rngs::OsRng;
use rand::RngCore;
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::time::{SystemTime, UNIX_EPOCH};
use thiserror::Error;
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::{Zeroize, ZeroizeOnDrop};

pub const MAX_PAYLOAD_BYTES: usize = 4096;
pub const PACKET_VERSION: u8 = 0x01;
pub const NONCE_LEN: usize = 12;
pub const PUBKEY_LEN: usize = 32;
/// Authenticated header: version(1) + counter(8) + timestamp_secs(8) + nonce(12) + sender_pub(32)
pub const HEADER_LEN: usize = 1 + 8 + 8 + NONCE_LEN + PUBKEY_LEN;
/// Strict freshness window for anti-replay protection (seconds).
pub const MAX_FRESHNESS_SECS: u64 = 15;
/// Maximum number of nonces retained in the LRU anti-replay cache.
pub const NONCE_CACHE_CAPACITY: usize = 1024;

const HKDF_INFO: &[u8] = b"GapWhisper-v1-X25519-AES256GCM";

#[derive(Debug, Error)]
pub enum CryptoError {
    #[error("payload exceeds maximum allowed size of {MAX_PAYLOAD_BYTES} bytes")]
    PayloadTooLarge,
    #[error("malformed encrypted packet header")]
    MalformedPacket,
    #[error("unsupported protocol version: {0}")]
    UnsupportedVersion(u8),
    #[error("packet rejected: outside {MAX_FRESHNESS_SECS}s anti-replay freshness window")]
    ExpiredTimestamp,
    #[error("packet rejected: duplicate nonce detected (replay attack)")]
    ReplayDetected,
    #[error("authenticated decryption failed (GCM tag mismatch)")]
    DecryptionFailed,
    #[error("HKDF key derivation failed")]
    KeyDerivationFailed,
}

/// Best-effort OS page lock so sensitive secrets never hit swap files.
fn lock_memory(ptr: *const u8, len: usize) -> bool {
    if len == 0 {
        return false;
    }
    #[cfg(windows)]
    unsafe {
        windows_sys::Win32::System::Memory::VirtualLock(ptr as *const core::ffi::c_void, len) != 0
    }
    #[cfg(unix)]
    unsafe {
        libc::mlock(ptr as *const core::ffi::c_void, len) == 0
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = (ptr, len);
        false
    }
}

fn unlock_memory(ptr: *const u8, len: usize) {
    if len == 0 {
        return;
    }
    #[cfg(windows)]
    unsafe {
        let _ =
            windows_sys::Win32::System::Memory::VirtualUnlock(ptr as *const core::ffi::c_void, len);
    }
    #[cfg(unix)]
    unsafe {
        let _ = libc::munlock(ptr as *const core::ffi::c_void, len);
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = (ptr, len);
    }
}

/// Page-locked, auto-zeroizing secret byte container.
#[derive(Zeroize)]
pub struct SecretBuffer {
    data: Vec<u8>,
    #[zeroize(skip)]
    locked: bool,
}

impl ZeroizeOnDrop for SecretBuffer {}

impl SecretBuffer {
    pub fn from_vec(data: Vec<u8>) -> Self {
        let locked = lock_memory(data.as_ptr(), data.len());
        Self { data, locked }
    }

    pub fn as_slice(&self) -> &[u8] {
        &self.data
    }

    pub fn wipe(&mut self) {
        if self.locked {
            unlock_memory(self.data.as_ptr(), self.data.len());
            self.locked = false;
        }
        self.data.zeroize();
        self.data.clear();
    }
}

impl Drop for SecretBuffer {
    fn drop(&mut self) {
        if self.locked {
            unlock_memory(self.data.as_ptr(), self.data.len());
            self.locked = false;
        }
        self.data.zeroize();
    }
}

/// Bounded LRU cache of recently observed 96-bit nonces.
pub struct NonceCache {
    seen: VecDeque<[u8; NONCE_LEN]>,
    capacity: usize,
}

impl NonceCache {
    pub fn new(capacity: usize) -> Self {
        Self {
            seen: VecDeque::with_capacity(capacity.min(2048)),
            capacity: capacity.max(16),
        }
    }

    /// Inserts a nonce if unseen. Returns `false` if it is a replay.
    pub fn check_and_insert(&mut self, nonce: [u8; NONCE_LEN]) -> bool {
        if let Some(pos) = self.seen.iter().position(|n| n == &nonce) {
            // Move to back to maintain LRU ordering.
            if let Some(existing) = self.seen.remove(pos) {
                self.seen.push_back(existing);
            }
            return false;
        }
        if self.seen.len() >= self.capacity {
            self.seen.pop_front();
        }
        self.seen.push_back(nonce);
        true
    }
}

/// Ephemeral session state holding an X25519 keypair, monotonic counter,
/// anti-replay nonce cache, and an optional decrypted secret vault.
pub struct EphemeralSession {
    secret: StaticSecret,
    public: PublicKey,
    counter: u64,
    nonce_cache: NonceCache,
    vault: Option<SecretBuffer>,
}

impl EphemeralSession {
    pub fn new() -> Self {
        let secret = StaticSecret::random_from_rng(OsRng);
        let public = PublicKey::from(&secret);
        Self {
            secret,
            public,
            counter: 0,
            nonce_cache: NonceCache::new(NONCE_CACHE_CAPACITY),
            vault: None,
        }
    }

    pub fn public_key(&self) -> PublicKey {
        self.public
    }

    /// Colon-separated 6-byte SHA-256 fingerprint of the ephemeral public key.
    pub fn fingerprint(&self) -> String {
        let digest = Sha256::digest(self.public.as_bytes());
        digest[..6]
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect::<Vec<_>>()
            .join(":")
    }

    fn derive_key(shared: &[u8; 32], nonce: &[u8; NONCE_LEN]) -> Result<[u8; 32], CryptoError> {
        let hk = Hkdf::<Sha256>::new(Some(nonce), shared);
        let mut okm = [0u8; 32];
        hk.expand(HKDF_INFO, &mut okm)
            .map_err(|_| CryptoError::KeyDerivationFailed)?;
        Ok(okm)
    }

    /// Encrypts plaintext using ephemeral X25519 ECDH + HKDF-SHA256 + AES-256-GCM.
    ///
    /// Returns `HEADER_LEN + ciphertext + 16-byte GCM tag`.
    pub fn seal(
        &mut self,
        plaintext: &[u8],
        peer_public: &PublicKey,
    ) -> Result<Vec<u8>, CryptoError> {
        if plaintext.len() > MAX_PAYLOAD_BYTES {
            return Err(CryptoError::PayloadTooLarge);
        }

        self.counter = self.counter.wrapping_add(1);
        let ts = now_epoch_secs();
        let mut nonce_bytes = [0u8; NONCE_LEN];
        OsRng.fill_bytes(&mut nonce_bytes);

        let mut header = [0u8; HEADER_LEN];
        header[0] = PACKET_VERSION;
        header[1..9].copy_from_slice(&self.counter.to_be_bytes());
        header[9..17].copy_from_slice(&ts.to_be_bytes());
        header[17..29].copy_from_slice(&nonce_bytes);
        header[29..61].copy_from_slice(self.public.as_bytes());

        let shared = self.secret.diffie_hellman(peer_public);
        let mut key_bytes = Self::derive_key(shared.as_bytes(), &nonce_bytes)?;
        let cipher = Aes256Gcm::new_from_slice(&key_bytes)
            .map_err(|_| CryptoError::KeyDerivationFailed)?;
        key_bytes.zeroize();

        let ciphertext = cipher
            .encrypt(
                Nonce::from_slice(&nonce_bytes),
                Payload {
                    msg: plaintext,
                    aad: &header,
                },
            )
            .map_err(|_| CryptoError::DecryptionFailed)?;

        let mut packet = Vec::with_capacity(HEADER_LEN + ciphertext.len());
        packet.extend_from_slice(&header);
        packet.extend_from_slice(&ciphertext);
        Ok(packet)
    }

    /// Verifies freshness, anti-replay nonce cache, and AES-256-GCM tag,
    /// returning the decrypted plaintext inside a zeroizing `SecretBuffer`.
    pub fn open(&mut self, packet: &[u8]) -> Result<SecretBuffer, CryptoError> {
        if packet.len() < HEADER_LEN + 16 {
            return Err(CryptoError::MalformedPacket);
        }

        let header = &packet[..HEADER_LEN];
        let version = header[0];
        if version != PACKET_VERSION {
            return Err(CryptoError::UnsupportedVersion(version));
        }

        let mut ts_bytes = [0u8; 8];
        ts_bytes.copy_from_slice(&header[9..17]);
        let packet_ts = u64::from_be_bytes(ts_bytes);
        let now = now_epoch_secs();
        if now.abs_diff(packet_ts) > MAX_FRESHNESS_SECS {
            return Err(CryptoError::ExpiredTimestamp);
        }

        let mut nonce_bytes = [0u8; NONCE_LEN];
        nonce_bytes.copy_from_slice(&header[17..29]);
        if !self.nonce_cache.check_and_insert(nonce_bytes) {
            return Err(CryptoError::ReplayDetected);
        }

        let mut sender_pub_bytes = [0u8; PUBKEY_LEN];
        sender_pub_bytes.copy_from_slice(&header[29..61]);
        let sender_pub = PublicKey::from(sender_pub_bytes);

        let shared = self.secret.diffie_hellman(&sender_pub);
        let mut key_bytes = Self::derive_key(shared.as_bytes(), &nonce_bytes)?;
        let cipher = Aes256Gcm::new_from_slice(&key_bytes)
            .map_err(|_| CryptoError::KeyDerivationFailed)?;
        key_bytes.zeroize();

        let plaintext = cipher
            .decrypt(
                Nonce::from_slice(&nonce_bytes),
                Payload {
                    msg: &packet[HEADER_LEN..],
                    aad: header,
                },
            )
            .map_err(|_| CryptoError::DecryptionFailed)?;

        if plaintext.len() > MAX_PAYLOAD_BYTES {
            return Err(CryptoError::PayloadTooLarge);
        }

        Ok(SecretBuffer::from_vec(plaintext))
    }

    pub fn store_vault(&mut self, secret: SecretBuffer) {
        self.wipe_vault();
        self.vault = Some(secret);
    }

    pub fn wipe_vault(&mut self) {
        if let Some(mut buf) = self.vault.take() {
            buf.wipe();
        }
    }
}

impl Default for EphemeralSession {
    fn default() -> Self {
        Self::new()
    }
}

fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_ecdh_aes_gcm() {
        let mut alice = EphemeralSession::new();
        let mut bob = EphemeralSession::new();
        let msg = b"GW-VAULT-KEY::X25519-TEST-SECRET";

        let packet = alice.seal(msg, &bob.public_key()).expect("seal ok");
        let opened = bob.open(&packet).expect("open ok");
        assert_eq!(opened.as_slice(), msg);
    }

    #[test]
    fn replay_packet_is_rejected() {
        let mut alice = EphemeralSession::new();
        let mut bob = EphemeralSession::new();
        let packet = alice.seal(b"secret", &bob.public_key()).unwrap();
        assert!(bob.open(&packet).is_ok());
        assert!(matches!(bob.open(&packet), Err(CryptoError::ReplayDetected)));
    }

    #[test]
    fn tampered_ciphertext_is_rejected() {
        let mut alice = EphemeralSession::new();
        let mut bob = EphemeralSession::new();
        let mut packet = alice.seal(b"integrity-check", &bob.public_key()).unwrap();
        let last = packet.len() - 1;
        packet[last] ^= 0xFF;
        assert!(matches!(
            bob.open(&packet),
            Err(CryptoError::DecryptionFailed)
        ));
    }

    #[test]
    fn expired_timestamp_is_rejected() {
        let mut alice = EphemeralSession::new();
        let mut bob = EphemeralSession::new();
        let mut packet = alice.seal(b"stale", &bob.public_key()).unwrap();
        let old_ts = now_epoch_secs().saturating_sub(MAX_FRESHNESS_SECS + 5);
        packet[9..17].copy_from_slice(&old_ts.to_be_bytes());
        assert!(matches!(
            bob.open(&packet),
            Err(CryptoError::ExpiredTimestamp)
        ));
    }

    #[test]
    fn oversized_payload_is_rejected() {
        let mut alice = EphemeralSession::new();
        let bob = EphemeralSession::new();
        let huge = vec![0x42u8; MAX_PAYLOAD_BYTES + 1];
        assert!(matches!(
            alice.seal(&huge, &bob.public_key()),
            Err(CryptoError::PayloadTooLarge)
        ));
    }
}
