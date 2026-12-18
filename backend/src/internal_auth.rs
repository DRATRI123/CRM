//! Signing of service-to-service requests (core API → intelligence service).
//!
//! Wire contract (mirrored in services/intelligence/app/internal_auth.py):
//!
//! ```text
//! X-Internal-Timestamp: <unix seconds>
//! X-Internal-Signature: v1=<hex(HMAC-SHA256(secret, canonical))>
//! canonical = "{timestamp}\n{METHOD}\n{path}\n{hex(sha256(body))}"
//! ```
//!
//! The same scheme signs calls in the other direction (intelligence → core,
//! the delegated read-only route). There `path` includes the query string,
//! so a query cannot be altered in transit.

use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

pub const TIMESTAMP_HEADER: &str = "x-internal-timestamp";
pub const SIGNATURE_HEADER: &str = "x-internal-signature";

fn canonical(timestamp: i64, method: &str, path: &str, body: &[u8]) -> String {
    let body_hash = hex::encode(Sha256::digest(body));
    format!("{timestamp}\n{}\n{path}\n{body_hash}", method.to_ascii_uppercase())
}

/// Compute the `X-Internal-Signature` header value.
pub fn sign(secret: &[u8], timestamp: i64, method: &str, path: &str, body: &[u8]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret).expect("HMAC accepts keys of any length");
    mac.update(canonical(timestamp, method, path, body).as_bytes());
    format!("v1={}", hex::encode(mac.finalize().into_bytes()))
}

/// Maximum accepted clock skew for signed requests.
pub const MAX_SKEW_SECS: i64 = 300;

/// Check a signature in constant time; rejects stale or future timestamps.
pub fn verify(secret: &[u8], timestamp: &str, signature: &str, method: &str, path: &str, body: &[u8]) -> bool {
    let Ok(ts) = timestamp.parse::<i64>() else { return false };
    if (chrono::Utc::now().timestamp() - ts).abs() > MAX_SKEW_SECS {
        return false;
    }
    let Some(given) = signature.strip_prefix("v1=").and_then(|h| hex::decode(h).ok()) else { return false };
    let mut mac = Hmac::<Sha256>::new_from_slice(secret).expect("HMAC accepts keys of any length");
    mac.update(canonical(ts, method, path, body).as_bytes());
    mac.verify_slice(&given).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Same vector as services/intelligence/tests/test_internal_auth.py.
    #[test]
    fn cross_language_vector() {
        assert_eq!(
            sign(b"test-secret", 1_700_000_000, "POST", "/internal/v1/ping", br#"{"hello":"world"}"#),
            "v1=0a96384591161b72a0c529c65a509c51bda907faf40ea0b0a6b6228218e2b5cb"
        );
    }

    #[test]
    fn verify_accepts_fresh_and_rejects_tampered_or_stale() {
        let now = chrono::Utc::now().timestamp();
        let sig = sign(b"k", now, "GET", "/internal/v1/delegated/leads?q=a", b"");
        assert!(verify(b"k", &now.to_string(), &sig, "GET", "/internal/v1/delegated/leads?q=a", b""));
        assert!(!verify(b"k", &now.to_string(), &sig, "GET", "/internal/v1/delegated/leads?q=b", b""));
        assert!(!verify(b"x", &now.to_string(), &sig, "GET", "/internal/v1/delegated/leads?q=a", b""));
        let old = now - 1000;
        let stale = sign(b"k", old, "GET", "/p", b"");
        assert!(!verify(b"k", &old.to_string(), &stale, "GET", "/p", b""));
        assert!(!verify(b"k", "nope", &sig, "GET", "/p", b""));
    }

    #[test]
    fn method_is_case_insensitive_and_body_bound() {
        let a = sign(b"k", 1, "post", "/p", b"{}");
        assert_eq!(a, sign(b"k", 1, "POST", "/p", b"{}"));
        assert_ne!(a, sign(b"k", 1, "POST", "/p", b"{ }"));
    }
}
