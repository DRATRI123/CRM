//! TOTP two-factor authentication: enrol, confirm, disable, recovery codes.

use axum::{Json, extract::State, http::StatusCode};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    audit::{self, AuditEvent},
    config::AuthConfig,
    crypto,
    db::{TenantContext, TenantTx},
    error::{AppError, AppResult},
    http::{AppState, client::ClientMeta},
};

use super::{AuthUser, password, totp};

fn now_secs() -> u64 {
    chrono::Utc::now().timestamp().max(0) as u64
}

/// Check a TOTP code (no reuse of a time step) or consume a recovery code.
/// `conn` must be scoped to `user_id`.
pub async fn verify_second_factor(
    conn: &mut PgConnection,
    cfg: &AuthConfig,
    user_id: Uuid,
    code: &str,
) -> Result<bool, AppError> {
    let row: Option<(Vec<u8>, String, Option<i64>)> = sqlx::query_as(
        "SELECT secret_ciphertext, key_id, last_used_step FROM mfa_totp WHERE user_id = $1 AND confirmed_at IS NOT NULL",
    )
    .bind(user_id)
    .fetch_optional(&mut *conn)
    .await?;
    let Some((ciphertext, key_id, last_step)) = row else { return Ok(false) };

    let digits: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    if digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_digit()) {
        let secret = cfg.open(Some(&key_id), &ciphertext)?;
        let Some(step) = totp::verify(&secret, &digits, now_secs()) else { return Ok(false) };
        // Conditional update makes concurrent use of the same code impossible.
        let n = sqlx::query(
            "UPDATE mfa_totp SET last_used_step = $2
              WHERE user_id = $1 AND (last_used_step IS NULL OR last_used_step < $2)",
        )
        .bind(user_id)
        .bind(step)
        .execute(&mut *conn)
        .await?
        .rows_affected();
        let _ = last_step;
        return Ok(n == 1);
    }

    let normalized = totp::normalize_recovery_code(code);
    if normalized.len() != 10 {
        return Ok(false);
    }
    let used = sqlx::query(
        "UPDATE mfa_recovery_codes SET used_at = now()
          WHERE id = (SELECT id FROM mfa_recovery_codes
                       WHERE user_id = $1 AND code_hash = $2 AND used_at IS NULL LIMIT 1)",
    )
    .bind(user_id)
    .bind(crypto::sha256(normalized.as_bytes()))
    .execute(conn)
    .await?
    .rows_affected();
    Ok(used == 1)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TotpEnrollment {
    /// Base32 secret for manual entry.
    pub secret: String,
    pub otpauth_url: String,
    /// QR code (PNG, base64) encoding `otpauth_url`.
    pub qr_png_base64: String,
}

/// Start TOTP enrolment (replaces any unconfirmed enrolment).
#[utoipa::path(post, path = "/api/v1/auth/mfa/totp/setup", tag = "auth", security(("bearer" = [])),
    responses((status = 200, body = TotpEnrollment), (status = 409)))]
pub async fn setup(State(state): State<AppState>, auth: AuthUser) -> AppResult<Json<TotpEnrollment>> {
    let cfg = &state.config.auth;
    let mut tx = TenantTx::begin(&state.pool, TenantContext::user_only(auth.user_id)).await?;
    let (email, enabled): (String, bool) = sqlx::query_as("SELECT email, mfa_enabled FROM users WHERE id = $1")
        .bind(auth.user_id)
        .fetch_one(tx.conn())
        .await?;
    if enabled {
        return Err(AppError::Conflict("two-factor authentication is already enabled".into()));
    }
    let secret = totp::new_secret();
    sqlx::query(
        "INSERT INTO mfa_totp (user_id, secret_ciphertext, key_id) VALUES ($1, $2, $3)
         ON CONFLICT (user_id) DO UPDATE SET secret_ciphertext = EXCLUDED.secret_ciphertext,
             key_id = EXCLUDED.key_id, confirmed_at = NULL, last_used_step = NULL, created_at = now()",
    )
    .bind(auth.user_id)
    .bind(cfg.seal(&secret))
    .bind(&cfg.data_key_id)
    .execute(tx.conn())
    .await?;
    tx.commit().await?;
    let e = totp::enrollment(&secret, &email);
    Ok(Json(TotpEnrollment { secret: e.secret_base32, otpauth_url: e.otpauth_url, qr_png_base64: e.qr_png_base64 }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CodeRequest {
    pub code: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RecoveryCodes {
    /// Shown once. Each code works one time.
    pub recovery_codes: Vec<String>,
}

async fn replace_recovery_codes(conn: &mut PgConnection, user_id: Uuid) -> Result<Vec<String>, AppError> {
    sqlx::query("DELETE FROM mfa_recovery_codes WHERE user_id = $1").bind(user_id).execute(&mut *conn).await?;
    let codes = totp::recovery_codes();
    for c in &codes {
        sqlx::query("INSERT INTO mfa_recovery_codes (id, user_id, code_hash) VALUES ($1, $2, $3)")
            .bind(Uuid::now_v7())
            .bind(user_id)
            .bind(crypto::sha256(totp::normalize_recovery_code(c).as_bytes()))
            .execute(&mut *conn)
            .await?;
    }
    Ok(codes)
}

/// Confirm enrolment with a first code; enables MFA and returns recovery codes.
#[utoipa::path(post, path = "/api/v1/auth/mfa/totp/confirm", tag = "auth", security(("bearer" = [])),
    request_body = CodeRequest, responses((status = 200, body = RecoveryCodes), (status = 422)))]
pub async fn confirm(
    State(state): State<AppState>,
    auth: AuthUser,
    meta: ClientMeta,
    Json(req): Json<CodeRequest>,
) -> AppResult<Json<RecoveryCodes>> {
    let cfg = &state.config.auth;
    let mut tx = TenantTx::begin(&state.pool, TenantContext::user_only(auth.user_id)).await?;
    let (ciphertext, key_id): (Vec<u8>, String) =
        sqlx::query_as("SELECT secret_ciphertext, key_id FROM mfa_totp WHERE user_id = $1 AND confirmed_at IS NULL")
            .bind(auth.user_id)
            .fetch_optional(tx.conn())
            .await?
            .ok_or_else(|| AppError::BadRequest("start two-factor setup first".into()))?;
    let secret = cfg.open(Some(&key_id), &ciphertext)?;
    let step = totp::verify(&secret, &req.code, now_secs()).ok_or_else(|| super::invalid("code", "is incorrect"))?;
    sqlx::query("UPDATE mfa_totp SET confirmed_at = now(), last_used_step = $2 WHERE user_id = $1")
        .bind(auth.user_id)
        .bind(step)
        .execute(tx.conn())
        .await?;
    sqlx::query("UPDATE users SET mfa_enabled = true WHERE id = $1").bind(auth.user_id).execute(tx.conn()).await?;
    let codes = replace_recovery_codes(tx.conn(), auth.user_id).await?;
    audit::record(
        tx.conn(),
        &AuditEvent::new("auth.mfa.enabled", "user").by_user(auth.user_id).resource(auth.user_id).request(
            meta.request_id,
            meta.ip,
            meta.user_agent,
        ),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(RecoveryCodes { recovery_codes: codes }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ReauthRequest {
    pub password: String,
    /// Authenticator or recovery code.
    pub code: String,
}

async fn check_password(conn: &mut PgConnection, user_id: Uuid, pw: &str) -> Result<(), AppError> {
    let hash: Option<String> =
        sqlx::query_scalar("SELECT password_hash FROM users WHERE id = $1").bind(user_id).fetch_one(conn).await?;
    if hash.is_some_and(|h| password::verify(pw, &h)) {
        Ok(())
    } else {
        Err(super::invalid("password", "is incorrect"))
    }
}

/// Turn off two-factor authentication (requires password and a code).
#[utoipa::path(post, path = "/api/v1/auth/mfa/totp/disable", tag = "auth", security(("bearer" = [])),
    request_body = ReauthRequest, responses((status = 204), (status = 422)))]
pub async fn disable(
    State(state): State<AppState>,
    auth: AuthUser,
    meta: ClientMeta,
    Json(req): Json<ReauthRequest>,
) -> AppResult<StatusCode> {
    state.limiter.hit(&format!("mfa:user:{}", auth.user_id), 6, std::time::Duration::from_secs(300)).await?;
    let mut tx = TenantTx::begin(&state.pool, TenantContext::user_only(auth.user_id)).await?;
    check_password(tx.conn(), auth.user_id, &req.password).await?;
    if !verify_second_factor(tx.conn(), &state.config.auth, auth.user_id, &req.code).await? {
        return Err(super::invalid("code", "is incorrect"));
    }
    sqlx::query("DELETE FROM mfa_totp WHERE user_id = $1").bind(auth.user_id).execute(tx.conn()).await?;
    sqlx::query("DELETE FROM mfa_recovery_codes WHERE user_id = $1").bind(auth.user_id).execute(tx.conn()).await?;
    sqlx::query("UPDATE users SET mfa_enabled = false WHERE id = $1").bind(auth.user_id).execute(tx.conn()).await?;
    audit::record(
        tx.conn(),
        &AuditEvent::new("auth.mfa.disabled", "user").by_user(auth.user_id).resource(auth.user_id).request(
            meta.request_id,
            meta.ip,
            meta.user_agent,
        ),
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PasswordRequest {
    pub password: String,
}

/// Replace all recovery codes (requires password).
#[utoipa::path(post, path = "/api/v1/auth/mfa/recovery-codes", tag = "auth", security(("bearer" = [])),
    request_body = PasswordRequest, responses((status = 200, body = RecoveryCodes), (status = 409)))]
pub async fn regenerate_recovery_codes(
    State(state): State<AppState>,
    auth: AuthUser,
    meta: ClientMeta,
    Json(req): Json<PasswordRequest>,
) -> AppResult<Json<RecoveryCodes>> {
    let mut tx = TenantTx::begin(&state.pool, TenantContext::user_only(auth.user_id)).await?;
    check_password(tx.conn(), auth.user_id, &req.password).await?;
    let enabled: bool = sqlx::query_scalar("SELECT mfa_enabled FROM users WHERE id = $1")
        .bind(auth.user_id)
        .fetch_one(tx.conn())
        .await?;
    if !enabled {
        return Err(AppError::Conflict("two-factor authentication is not enabled".into()));
    }
    let codes = replace_recovery_codes(tx.conn(), auth.user_id).await?;
    audit::record(
        tx.conn(),
        &AuditEvent::new("auth.mfa.recovery_codes_regenerated", "user")
            .by_user(auth.user_id)
            .resource(auth.user_id)
            .request(meta.request_id, meta.ip, meta.user_agent),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(RecoveryCodes { recovery_codes: codes }))
}
