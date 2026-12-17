//! Short-lived signed tokens (HS256).
//!
//! * `access` — 15 min, authorises API calls; bound to a session (`sid`) that
//!   is checked on every request, so revocation is immediate.
//! * `mfa`    — 5 min, proves the password step succeeded; only accepted by
//!   `POST /auth/login/mfa`.

use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation, decode, encode};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

const ISSUER: &str = "crm-api";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TokenKind {
    Access,
    Mfa,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Claims {
    pub sub: Uuid,
    /// Session id (access tokens only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sid: Option<Uuid>,
    pub typ: TokenKind,
    pub iat: i64,
    pub exp: i64,
    pub iss: String,
}

pub fn issue(secret: &[u8], kind: TokenKind, user: Uuid, sid: Option<Uuid>, ttl_secs: i64) -> String {
    let now = chrono::Utc::now().timestamp();
    let claims = Claims { sub: user, sid, typ: kind, iat: now, exp: now + ttl_secs, iss: ISSUER.into() };
    encode(&Header::new(Algorithm::HS256), &claims, &EncodingKey::from_secret(secret)).expect("JWT encoding")
}

/// Verify signature, expiry, issuer and token kind.
pub fn verify(secret: &[u8], token: &str, kind: TokenKind) -> Option<Claims> {
    let mut v = Validation::new(Algorithm::HS256);
    v.set_issuer(&[ISSUER]);
    v.leeway = 5;
    let claims = decode::<Claims>(token, &DecodingKey::from_secret(secret), &v).ok()?.claims;
    (claims.typ == kind).then_some(claims)
}

#[cfg(test)]
mod tests {
    use super::*;

    const K: &[u8] = b"0123456789abcdef0123456789abcdef";

    #[test]
    fn round_trip_and_kind_binding() {
        let u = Uuid::now_v7();
        let t = issue(K, TokenKind::Access, u, Some(u), 60);
        assert_eq!(verify(K, &t, TokenKind::Access).unwrap().sub, u);
        assert!(verify(K, &t, TokenKind::Mfa).is_none(), "an access token is not an MFA token");
        assert!(verify(b"another-secret-another-secret-xx", &t, TokenKind::Access).is_none());
    }

    #[test]
    fn expired_tokens_are_rejected() {
        let t = issue(K, TokenKind::Access, Uuid::now_v7(), None, -60);
        assert!(verify(K, &t, TokenKind::Access).is_none());
    }

    #[test]
    fn alg_none_is_rejected() {
        // header {"alg":"none","typ":"JWT"}
        let forged = "eyJhbGciOiJub25lIiwidHlwIjoiSldUIn0.eyJzdWIiOiIwMTkwMDAwMC0wMDAwLTcwMDAtODAwMC0wMDAwMDAwMDAwMDAiLCJ0eXAiOiJhY2Nlc3MiLCJpYXQiOjAsImV4cCI6OTk5OTk5OTk5OSwiaXNzIjoiY3JtLWFwaSJ9.";
        assert!(verify(K, forged, TokenKind::Access).is_none());
    }
}
