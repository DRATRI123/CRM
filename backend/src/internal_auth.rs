//! Signing of service-to-service requests (core API → intelligence service).
//!
//! Wire contract (mirrored in services/intelligence/app/internal_auth.py):
//!
//! ```text
//! X-Internal-Timestamp: <unix seconds>
//! X-Internal-Signature: v1=<hex(HMAC-SHA256(secret, canonical))>
//! canonical = "{timestamp}\n{METHOD}\n{path}\n{hex(sha256(body))}"
//! ```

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
    fn method_is_case_insensitive_and_body_bound() {
        let a = sign(b"k", 1, "post", "/p", b"{}");
        assert_eq!(a, sign(b"k", 1, "POST", "/p", b"{}"));
        assert_ne!(a, sign(b"k", 1, "POST", "/p", b"{ }"));
    }
}
