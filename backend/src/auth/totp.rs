//! RFC 6238 TOTP (SHA-1, 6 digits, 30 s) and recovery codes.

use totp_rs::{Algorithm, TOTP};

pub const STEP_SECS: u64 = 30;

pub fn new_secret() -> [u8; 20] {
    crate::crypto::random_bytes::<20>()
}

fn totp(secret: &[u8], account: &str) -> TOTP {
    TOTP::new(Algorithm::SHA1, 6, 1, STEP_SECS, secret.to_vec(), Some("Ledger".into()), account.to_owned())
        .expect("160-bit secret is valid")
}

pub struct Enrollment {
    pub secret_base32: String,
    pub otpauth_url: String,
    pub qr_png_base64: String,
}

pub fn enrollment(secret: &[u8], account: &str) -> Enrollment {
    let t = totp(secret, account);
    Enrollment {
        secret_base32: t.get_secret_base32(),
        otpauth_url: t.get_url(),
        qr_png_base64: t.get_qr_base64().unwrap_or_default(),
    }
}

/// Verify `code` at unix time `now`, allowing ±1 step of clock drift.
/// Returns the matched time step; callers reject steps `<= last_used_step`
/// so a code can never be used twice.
pub fn verify(secret: &[u8], code: &str, now: u64) -> Option<i64> {
    let code = code.trim().replace(' ', "");
    if code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let t = totp(secret, "");
    let current = now / STEP_SECS;
    let mut matched = None;
    for step in [current.saturating_sub(1), current, current + 1] {
        let expected = t.generate(step * STEP_SECS);
        // Constant-time comparison; evaluate every candidate.
        if constant_eq(expected.as_bytes(), code.as_bytes()) {
            matched = Some(step as i64);
        }
    }
    matched
}

fn constant_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

const RECOVERY_ALPHABET: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";

/// Ten single-use recovery codes like `k7mq-2xpa-9t`.
pub fn recovery_codes() -> Vec<String> {
    (0..10)
        .map(|_| {
            let bytes = crate::crypto::random_bytes::<10>();
            let s: String =
                bytes.iter().map(|b| RECOVERY_ALPHABET[*b as usize % RECOVERY_ALPHABET.len()] as char).collect();
            format!("{}-{}-{}", &s[0..4], &s[4..8], &s[8..10])
        })
        .collect()
}

/// Canonical form for hashing: lowercase, separators removed.
pub fn normalize_recovery_code(code: &str) -> String {
    code.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_lowercase()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc6238_vector() {
        // RFC 6238 Appendix B, SHA-1 secret "12345678901234567890", T=59 → 94287082 (8 digits) → 287082.
        let secret = b"12345678901234567890";
        assert_eq!(verify(secret, "287082", 59), Some(1));
        assert_eq!(verify(secret, "287 082", 59), Some(1));
        assert_eq!(verify(secret, "000000", 59), None);
        assert_eq!(verify(secret, "28708", 59), None);
        // Drift of one step is tolerated, two is not.
        assert_eq!(verify(secret, "287082", 59 + 30), Some(1));
        assert_eq!(verify(secret, "287082", 59 + 61), None);
    }

    #[test]
    fn recovery_codes_shape() {
        let codes = recovery_codes();
        assert_eq!(codes.len(), 10);
        assert!(codes.iter().all(|c| c.len() == 12));
        assert_eq!(normalize_recovery_code("K7MQ-2XPA-9T"), "k7mq2xpa9t");
    }
}
