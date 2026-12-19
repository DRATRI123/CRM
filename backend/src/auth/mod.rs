//! Identity: registration, login (+ MFA), sessions with rotating refresh
//! tokens, password reset, and the [`AuthUser`] extractor that every
//! protected endpoint uses.

pub mod account;
pub mod google;
pub mod jwt;
pub mod mfa;
pub mod password;
pub mod routes;
pub mod session;
pub mod totp;

use axum::{
    extract::FromRequestParts,
    http::{HeaderMap, header, request::Parts},
};
use axum_extra::extract::cookie::{Cookie, SameSite};
use serde_json::json;
use uuid::Uuid;

use crate::{
    db::{TenantContext, TenantTx},
    error::AppError,
    http::AppState,
};

pub const REFRESH_COOKIE: &str = "crm_rt";
pub const REFRESH_COOKIE_PATH: &str = "/api/v1/auth";
/// Custom header required on cookie-authenticated endpoints. A cross-site
/// form or image cannot set it, and a cross-origin script triggers a CORS
/// preflight that the allow-list rejects — together with `SameSite=Strict`
/// this closes CSRF on refresh/logout.
pub const CSRF_HEADER: &str = "x-csrf-protection";

/// Set on a request authenticated with an API key (see
/// `integrations::api_keys`). Such a request acts as the key's owner, only in
/// the key's company, and only through company endpoints.
#[derive(Debug, Clone, Copy)]
pub struct ApiKeyGrant {
    pub key_id: Uuid,
    pub company_id: Uuid,
    pub read_only: bool,
}

/// Marker the company extractor sets before authenticating, so an API key is
/// accepted there and nowhere else.
#[derive(Debug, Clone, Copy)]
pub struct CompanyScoped;

/// An authenticated request: valid access token bound to an active session.
#[derive(Debug, Clone, Copy)]
pub struct AuthUser {
    pub user_id: Uuid,
    pub session_id: Uuid,
}

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        if let Some(user) = parts.extensions.get::<AuthUser>() {
            if parts.extensions.get::<ApiKeyGrant>().is_some() && parts.extensions.get::<CompanyScoped>().is_none() {
                return Err(AppError::Forbidden(
                    "API keys work only with company data; sign in to manage your account".into(),
                ));
            }
            return Ok(*user);
        }
        let token = bearer(&parts.headers).ok_or(AppError::Unauthenticated)?;
        let claims = jwt::verify(&state.config.auth.jwt_secret, token, jwt::TokenKind::Access)
            .ok_or_else(|| AppError::Unauthorized("invalid or expired access token".into()))?;
        let sid = claims.sid.ok_or(AppError::Unauthenticated)?;

        // Revocation is immediate: the session must still be active.
        if !session_active(&state.pool, claims.sub, sid).await? {
            return Err(AppError::Unauthorized("session has ended; sign in again".into()));
        }
        let user = AuthUser { user_id: claims.sub, session_id: sid };
        parts.extensions.insert(user);
        Ok(user)
    }
}

/// True while the session is active and unexpired and its user is active.
pub async fn session_active(pool: &sqlx::PgPool, user: Uuid, sid: Uuid) -> Result<bool, AppError> {
    let mut tx = TenantTx::begin(pool, TenantContext::user_only(user)).await?;
    let active: Option<bool> = sqlx::query_scalar(
        "SELECT s.status = 'active' AND s.expires_at > now() AND u.status = 'active'
           FROM sessions s JOIN users u ON u.id = s.user_id
          WHERE s.id = $1 AND s.user_id = $2",
    )
    .bind(sid)
    .bind(user)
    .fetch_optional(tx.conn())
    .await?;
    tx.commit().await?;
    Ok(active == Some(true))
}

pub fn bearer(headers: &HeaderMap) -> Option<&str> {
    let v = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = v.split_once(' ')?;
    scheme.eq_ignore_ascii_case("bearer").then_some(token.trim())
}

pub fn require_csrf_header(headers: &HeaderMap) -> Result<(), AppError> {
    if headers.get(CSRF_HEADER).is_some() {
        Ok(())
    } else {
        Err(AppError::Forbidden(format!("missing {CSRF_HEADER} header")))
    }
}

pub fn refresh_cookie(token: String, max_age_days: i64, secure: bool) -> Cookie<'static> {
    Cookie::build((REFRESH_COOKIE, token))
        .http_only(true)
        .secure(secure)
        .same_site(SameSite::Strict)
        .path(REFRESH_COOKIE_PATH)
        .max_age(time_days(max_age_days))
        .build()
}

pub fn clear_refresh_cookie(secure: bool) -> Cookie<'static> {
    Cookie::build((REFRESH_COOKIE, ""))
        .http_only(true)
        .secure(secure)
        .same_site(SameSite::Strict)
        .path(REFRESH_COOKIE_PATH)
        .max_age(time_days(0))
        .build()
}

fn time_days(days: i64) -> time::Duration {
    time::Duration::days(days)
}

/// `422` with `{"field": "message"}` details.
pub fn invalid(field: &str, message: &str) -> AppError {
    AppError::Validation(json!({ field: message }))
}

/// Normalise and sanity-check an email address.
pub fn normalize_email(raw: &str) -> Result<String, AppError> {
    let email = raw.trim().to_lowercase();
    let ok = email.len() <= 254
        && !email.chars().any(char::is_whitespace)
        && matches!(email.split_once('@'), Some((local, domain))
            if !local.is_empty() && domain.contains('.') && !domain.starts_with('.') && !domain.ends_with('.') && !domain.contains('@'));
    if ok { Ok(email) } else { Err(invalid("email", "is not a valid email address")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn email_normalisation() {
        assert_eq!(normalize_email("  Priya@Example.IN ").unwrap(), "priya@example.in");
        for bad in ["", "no-at", "@x.com", "a@b", "a@.com", "a b@x.com", "a@b@c.com", "a@x.com."] {
            assert!(normalize_email(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn bearer_parsing() {
        let mut h = HeaderMap::new();
        h.insert(header::AUTHORIZATION, "Bearer abc.def".parse().unwrap());
        assert_eq!(bearer(&h), Some("abc.def"));
        h.insert(header::AUTHORIZATION, "Basic abc".parse().unwrap());
        assert_eq!(bearer(&h), None);
    }
}
