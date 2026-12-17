//! Small, audited building blocks: random tokens, hashing, and AES-256-GCM
//! encryption for sensitive columns.

use aes_gcm::{
    Aes256Gcm, KeyInit, Nonce,
    aead::{Aead, AeadCore, OsRng as AeadOsRng},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use rand::{RngCore, rngs::OsRng};
use sha2::{Digest, Sha256};

/// A URL-safe random token with `bytes` bytes of entropy.
pub fn random_token(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    OsRng.fill_bytes(&mut buf);
    URL_SAFE_NO_PAD.encode(buf)
}

pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut buf = [0u8; N];
    OsRng.fill_bytes(&mut buf);
    buf
}

/// SHA-256 digest; used to store high-entropy tokens (refresh, reset,
/// recovery codes) so a database leak does not leak usable credentials.
pub fn sha256(data: &[u8]) -> Vec<u8> {
    Sha256::digest(data).to_vec()
}

/// Encrypt `plaintext`; output is `nonce(12) || ciphertext+tag`.
pub fn encrypt(key: &[u8; 32], plaintext: &[u8]) -> Vec<u8> {
    let cipher = Aes256Gcm::new(key.into());
    let nonce = Aes256Gcm::generate_nonce(&mut AeadOsRng);
    let mut out = nonce.to_vec();
    out.extend(cipher.encrypt(&nonce, plaintext).expect("AES-GCM encryption cannot fail for in-memory data"));
    out
}

pub fn decrypt(key: &[u8; 32], blob: &[u8]) -> Result<Vec<u8>, anyhow::Error> {
    if blob.len() < 12 + 16 {
        anyhow::bail!("ciphertext too short");
    }
    let (nonce, ct) = blob.split_at(12);
    Aes256Gcm::new(key.into())
        .decrypt(Nonce::from_slice(nonce), ct)
        .map_err(|_| anyhow::anyhow!("decryption failed (wrong key or tampered data)"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encrypt_round_trip_and_tamper_detection() {
        let key = random_bytes::<32>();
        let mut blob = encrypt(&key, b"totp-secret");
        assert_eq!(decrypt(&key, &blob).unwrap(), b"totp-secret");
        let last = blob.len() - 1;
        blob[last] ^= 1;
        assert!(decrypt(&key, &blob).is_err());
        assert!(decrypt(&random_bytes::<32>(), &encrypt(&key, b"x")).is_err());
    }

    #[test]
    fn tokens_are_unique_and_url_safe() {
        let a = random_token(32);
        assert_ne!(a, random_token(32));
        assert_eq!(a.len(), 43);
        assert!(a.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'));
    }
}
