//! Public authentication endpoints: register, login (+MFA step), refresh,
//! logout, forgotten/reset password.

use std::time::Duration;

use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode},
};
use axum_extra::extract::CookieJar;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    audit::{self, AuditEvent},
    crypto,
    db::{TenantContext, TenantTx},
    error::{AppError, AppResult},
    http::{AppState, client::ClientMeta},
    mail::OutgoingMail,
};

use super::{
    REFRESH_COOKIE,
    account::{UserProfile, load_profile},
    clear_refresh_cookie, invalid, jwt, mfa, normalize_email, password, refresh_cookie, require_csrf_header,
    session::{self, AccessToken, IssuedTokens},
};

const MINUTE: Duration = Duration::from_secs(60);
const MFA_TOKEN_TTL_SECS: i64 = 300;
const RESET_TOKEN_TTL_MINUTES: i64 = 60;
const BAD_CREDENTIALS: &str = "invalid email or password";

#[derive(Debug, Deserialize, ToSchema)]
pub struct RegisterRequest {
    pub email: String,
    pub full_name: String,
    pub password: String,
    /// `en`, `gu` or `hi`.
    #[serde(default)]
    pub locale: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct LoginRequest {
    pub email: String,
    pub password: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct MfaLoginRequest {
    pub mfa_token: String,
    /// A 6-digit authenticator code or a recovery code.
    pub code: String,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum LoginResponse {
    Authenticated {
        #[serde(flatten)]
        token: AccessToken,
        user: Box<UserProfile>,
    },
    /// Password accepted; submit a second factor to `/auth/login/mfa`.
    MfaRequired { mfa_token: String, expires_in: i64 },
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ForgotPasswordRequest {
    pub email: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ResetPasswordRequest {
    pub token: String,
    pub new_password: String,
}

fn with_session(state: &AppState, jar: CookieJar, issued: IssuedTokens) -> (CookieJar, AccessToken) {
    let cfg = &state.config.auth;
    let jar = jar.add(refresh_cookie(issued.refresh_token, cfg.session_ttl_days, cfg.secure_cookies));
    (jar, AccessToken::new(issued.access_token, cfg))
}

/// Create an account and sign in.
#[utoipa::path(post, path = "/api/v1/auth/register", tag = "auth", request_body = RegisterRequest,
    responses((status = 201, body = LoginResponse), (status = 409), (status = 422), (status = 429)))]
pub async fn register(
    State(state): State<AppState>,
    meta: ClientMeta,
    jar: CookieJar,
    Json(req): Json<RegisterRequest>,
) -> AppResult<(StatusCode, CookieJar, Json<LoginResponse>)> {
    if !state.config.auth.allow_signup {
        return Err(AppError::Forbidden(
            "self-service sign-up is disabled; ask an administrator for an invitation".into(),
        ));
    }
    state.limiter.hit(&format!("register:ip:{}", meta.ip_key()), 10, 60 * MINUTE).await?;
    let email = normalize_email(&req.email)?;
    let full_name = req.full_name.trim();
    if full_name.is_empty() || full_name.chars().count() > 200 {
        return Err(invalid("full_name", "must be between 1 and 200 characters"));
    }
    if let Some(reason) = password::policy_violation(&req.password, &email) {
        return Err(invalid("password", reason));
    }
    let locale = req.locale.as_deref().unwrap_or("en");
    if !["en", "gu", "hi"].contains(&locale) {
        return Err(invalid("locale", "must be one of en, gu, hi"));
    }

    let hash = password::hash(&req.password);
    let user_id = Uuid::now_v7();
    let mut tx = TenantTx::begin(&state.pool, TenantContext::default()).await?;
    let exists: Option<Uuid> =
        sqlx::query_scalar("SELECT id FROM auth_lookup_user($1)").bind(&email).fetch_optional(tx.conn()).await?;
    if exists.is_some() {
        return Err(AppError::Conflict("an account with this email already exists".into()));
    }
    sqlx::query("SELECT auth_register_user($1, $2, $3, $4, $5)")
        .bind(user_id)
        .bind(&email)
        .bind(full_name)
        .bind(&hash)
        .bind(locale)
        .execute(tx.conn())
        .await?;
    tx.commit().await?;

    let mut tx = TenantTx::begin(&state.pool, TenantContext::user_only(user_id)).await?;
    audit::record(
        tx.conn(),
        &AuditEvent::new("auth.user.registered", "user").by_user(user_id).resource(user_id).request(
            meta.request_id.clone(),
            meta.ip,
            meta.user_agent.clone(),
        ),
    )
    .await?;
    let issued = session::create(tx.conn(), &state.config.auth, user_id, &meta).await?;
    let user = load_profile(tx.conn(), user_id).await?;
    tx.commit().await?;
    let (jar, token) = with_session(&state, jar, issued);
    Ok((StatusCode::CREATED, jar, Json(LoginResponse::Authenticated { token, user: Box::new(user) })))
}

#[derive(sqlx::FromRow)]
struct LookupRow {
    id: Uuid,
    password_hash: Option<String>,
    status: String,
    locked_until: Option<DateTime<Utc>>,
    mfa_enabled: bool,
}

/// Sign in with email and password.
#[utoipa::path(post, path = "/api/v1/auth/login", tag = "auth", request_body = LoginRequest,
    responses((status = 200, body = LoginResponse), (status = 401), (status = 403), (status = 429)))]
pub async fn login(
    State(state): State<AppState>,
    meta: ClientMeta,
    jar: CookieJar,
    Json(req): Json<LoginRequest>,
) -> AppResult<(CookieJar, Json<LoginResponse>)> {
    let cfg = &state.config.auth;
    let email = req.email.trim().to_lowercase();
    if let Err(e) = rate_limit_login(&state, &meta, &email).await {
        let mut tx = TenantTx::begin(&state.pool, TenantContext::default()).await?;
        session::record_login(tx.conn(), None, &email, false, Some("rate_limited"), &meta).await?;
        tx.commit().await?;
        return Err(e);
    }

    let mut tx = TenantTx::begin(&state.pool, TenantContext::default()).await?;
    let row: Option<LookupRow> =
        sqlx::query_as("SELECT * FROM auth_lookup_user($1)").bind(&email).fetch_optional(tx.conn()).await?;
    let Some(user) = row.filter(|u| u.password_hash.is_some()) else {
        password::verify_dummy(&req.password);
        session::record_login(tx.conn(), None, &email, false, Some("bad_credentials"), &meta).await?;
        tx.commit().await?;
        return Err(AppError::Unauthorized(BAD_CREDENTIALS.into()));
    };
    tx.commit().await?;

    let mut tx = TenantTx::begin(&state.pool, TenantContext::user_only(user.id)).await?;
    let password_ok = password::verify(&req.password, user.password_hash.as_deref().unwrap_or_default());
    if !password_ok {
        register_failure(tx.conn(), user.id, cfg.max_failed_logins, cfg.lockout_minutes).await?;
        session::record_login(tx.conn(), Some(user.id), &email, false, Some("bad_credentials"), &meta).await?;
        tx.commit().await?;
        return Err(AppError::Unauthorized(BAD_CREDENTIALS.into()));
    }
    if user.locked_until.is_some_and(|t| t > Utc::now()) {
        session::record_login(tx.conn(), Some(user.id), &email, false, Some("locked"), &meta).await?;
        tx.commit().await?;
        return Err(AppError::Forbidden(
            "too many failed sign-in attempts; try again later or reset your password".into(),
        ));
    }
    if user.status != "active" {
        session::record_login(tx.conn(), Some(user.id), &email, false, Some("disabled"), &meta).await?;
        tx.commit().await?;
        return Err(AppError::Forbidden("this account is disabled".into()));
    }

    if user.mfa_enabled {
        tx.commit().await?;
        let mfa_token = jwt::issue(&cfg.jwt_secret, jwt::TokenKind::Mfa, user.id, None, MFA_TOKEN_TTL_SECS);
        return Ok((jar, Json(LoginResponse::MfaRequired { mfa_token, expires_in: MFA_TOKEN_TTL_SECS })));
    }

    let issued = session::create(tx.conn(), cfg, user.id, &meta).await?;
    let profile = load_profile(tx.conn(), user.id).await?;
    tx.commit().await?;
    let (jar, token) = with_session(&state, jar, issued);
    Ok((jar, Json(LoginResponse::Authenticated { token, user: Box::new(profile) })))
}

async fn rate_limit_login(state: &AppState, meta: &ClientMeta, email: &str) -> Result<(), AppError> {
    state.limiter.hit(&format!("login:ip:{}", meta.ip_key()), 30, 5 * MINUTE).await?;
    state.limiter.hit(&format!("login:email:{email}"), 10, 15 * MINUTE).await
}

async fn register_failure(
    conn: &mut sqlx::PgConnection,
    user_id: Uuid,
    max: i32,
    lock_minutes: i64,
) -> Result<(), AppError> {
    sqlx::query(
        "UPDATE users SET failed_login_count = failed_login_count + 1,
                locked_until = CASE WHEN failed_login_count + 1 >= $2
                                    THEN now() + make_interval(mins => $3::int) ELSE locked_until END
          WHERE id = $1",
    )
    .bind(user_id)
    .bind(max)
    .bind(lock_minutes as i32)
    .execute(conn)
    .await?;
    Ok(())
}

/// Complete a sign-in with a second factor.
#[utoipa::path(post, path = "/api/v1/auth/login/mfa", tag = "auth", request_body = MfaLoginRequest,
    responses((status = 200, body = LoginResponse), (status = 401), (status = 429)))]
pub async fn login_mfa(
    State(state): State<AppState>,
    meta: ClientMeta,
    jar: CookieJar,
    Json(req): Json<MfaLoginRequest>,
) -> AppResult<(CookieJar, Json<LoginResponse>)> {
    let cfg = &state.config.auth;
    let claims = jwt::verify(&cfg.jwt_secret, &req.mfa_token, jwt::TokenKind::Mfa)
        .ok_or_else(|| AppError::Unauthorized("sign-in attempt expired; start again".into()))?;
    state.limiter.hit(&format!("mfa:user:{}", claims.sub), 6, 5 * MINUTE).await?;

    let mut tx = TenantTx::begin(&state.pool, TenantContext::user_only(claims.sub)).await?;
    if !mfa::verify_second_factor(tx.conn(), cfg, claims.sub, &req.code).await? {
        register_failure(tx.conn(), claims.sub, cfg.max_failed_logins, cfg.lockout_minutes).await?;
        session::record_login(tx.conn(), Some(claims.sub), "", false, Some("mfa_failed"), &meta).await?;
        tx.commit().await?;
        return Err(AppError::Unauthorized("invalid verification code".into()));
    }
    let blocked: bool = sqlx::query_scalar(
        "SELECT status <> 'active' OR coalesce(locked_until > now(), false) FROM users WHERE id = $1",
    )
    .bind(claims.sub)
    .fetch_one(tx.conn())
    .await?;
    if blocked {
        tx.commit().await?;
        return Err(AppError::Forbidden("this account cannot sign in right now".into()));
    }
    let issued = session::create(tx.conn(), cfg, claims.sub, &meta).await?;
    let profile = load_profile(tx.conn(), claims.sub).await?;
    tx.commit().await?;
    let (jar, token) = with_session(&state, jar, issued);
    Ok((jar, Json(LoginResponse::Authenticated { token, user: Box::new(profile) })))
}

/// Rotate the refresh-token cookie and get a new access token.
#[utoipa::path(post, path = "/api/v1/auth/refresh", tag = "auth",
    params(("x-csrf-protection" = String, Header, description = "Any value; required")),
    responses((status = 200, body = AccessToken), (status = 401)))]
pub async fn refresh(
    State(state): State<AppState>,
    meta: ClientMeta,
    headers: HeaderMap,
    jar: CookieJar,
) -> AppResult<(CookieJar, Json<AccessToken>)> {
    require_csrf_header(&headers)?;
    state.limiter.hit(&format!("refresh:ip:{}", meta.ip_key()), 120, 5 * MINUTE).await?;
    let token = jar.get(REFRESH_COOKIE).map(|c| c.value().to_owned()).ok_or(AppError::Unauthenticated)?;
    match session::rotate(&state.pool, &state.config.auth, &token, &meta).await {
        Ok(issued) => {
            let (jar, access) = with_session(&state, jar, issued);
            Ok((jar, Json(access)))
        }
        Err(e) => Err(e),
    }
}

/// End the current session (identified by the refresh cookie).
#[utoipa::path(post, path = "/api/v1/auth/logout", tag = "auth",
    params(("x-csrf-protection" = String, Header, description = "Any value; required")),
    responses((status = 204)))]
pub async fn logout(
    State(state): State<AppState>,
    meta: ClientMeta,
    headers: HeaderMap,
    jar: CookieJar,
) -> AppResult<(StatusCode, CookieJar)> {
    require_csrf_header(&headers)?;
    if let Some(cookie) = jar.get(REFRESH_COOKIE)
        && let Some((user_id, session_id)) = session::session_for_refresh_token(&state.pool, cookie.value()).await?
    {
        let mut tx = TenantTx::begin(&state.pool, TenantContext::user_only(user_id)).await?;
        if session::revoke(tx.conn(), user_id, session_id, "logout").await? {
            audit::record(
                tx.conn(),
                &AuditEvent::new("auth.session.logout", "session").by_user(user_id).resource(session_id).request(
                    meta.request_id.clone(),
                    meta.ip,
                    meta.user_agent.clone(),
                ),
            )
            .await?;
        }
        tx.commit().await?;
    }
    Ok((StatusCode::NO_CONTENT, jar.add(clear_refresh_cookie(state.config.auth.secure_cookies))))
}

/// Email a password-reset link. Always answers 202 so it cannot be used to
/// discover which addresses have accounts.
#[utoipa::path(post, path = "/api/v1/auth/password/forgot", tag = "auth", request_body = ForgotPasswordRequest,
    responses((status = 202), (status = 429)))]
pub async fn forgot_password(
    State(state): State<AppState>,
    meta: ClientMeta,
    Json(req): Json<ForgotPasswordRequest>,
) -> AppResult<StatusCode> {
    let email = normalize_email(&req.email)?;
    state.limiter.hit(&format!("forgot:ip:{}", meta.ip_key()), 10, 60 * MINUTE).await?;
    state.limiter.hit(&format!("forgot:email:{email}"), 3, 60 * MINUTE).await?;

    let mut tx = TenantTx::begin(&state.pool, TenantContext::default()).await?;
    let row: Option<LookupRow> =
        sqlx::query_as("SELECT * FROM auth_lookup_user($1)").bind(&email).fetch_optional(tx.conn()).await?;
    tx.commit().await?;
    let Some(user) = row.filter(|u| u.status == "active") else {
        return Ok(StatusCode::ACCEPTED);
    };

    let token = crypto::random_token(32);
    let mut tx = TenantTx::begin(&state.pool, TenantContext::user_only(user.id)).await?;
    // Only the newest link works.
    sqlx::query("UPDATE password_reset_tokens SET used_at = now() WHERE user_id = $1 AND used_at IS NULL")
        .bind(user.id)
        .execute(tx.conn())
        .await?;
    sqlx::query(
        "INSERT INTO password_reset_tokens (id, user_id, token_hash, expires_at)
         VALUES ($1, $2, $3, now() + make_interval(mins => $4::int))",
    )
    .bind(Uuid::now_v7())
    .bind(user.id)
    .bind(crypto::sha256(token.as_bytes()))
    .bind(RESET_TOKEN_TTL_MINUTES as i32)
    .execute(tx.conn())
    .await?;
    audit::record(
        tx.conn(),
        &AuditEvent::new("auth.password.reset_requested", "user").by_user(user.id).resource(user.id).request(
            meta.request_id.clone(),
            meta.ip,
            meta.user_agent.clone(),
        ),
    )
    .await?;
    tx.commit().await?;

    let link = format!("{}/reset-password?token={token}", state.config.public_web_url.trim_end_matches('/'));
    let mail = OutgoingMail {
        to: email,
        subject: "Reset your Ledger password".into(),
        body: format!(
            "Someone asked to reset the password for your Ledger account.\n\n\
             Open this link within {RESET_TOKEN_TTL_MINUTES} minutes to choose a new password:\n{link}\n\n\
             If this wasn't you, ignore this email — your password stays the same."
        ),
    };
    if let Err(e) = state.mailer.send(mail).await {
        tracing::error!(error = %e, "failed to send password reset email");
    }
    Ok(StatusCode::ACCEPTED)
}

#[derive(sqlx::FromRow)]
struct ResetRow {
    id: Uuid,
    user_id: Uuid,
    expires_at: DateTime<Utc>,
    used_at: Option<DateTime<Utc>>,
}

/// Set a new password using a reset link. Signs out every session.
#[utoipa::path(post, path = "/api/v1/auth/password/reset", tag = "auth", request_body = ResetPasswordRequest,
    responses((status = 204), (status = 400), (status = 422)))]
pub async fn reset_password(
    State(state): State<AppState>,
    meta: ClientMeta,
    Json(req): Json<ResetPasswordRequest>,
) -> AppResult<StatusCode> {
    state.limiter.hit(&format!("reset:ip:{}", meta.ip_key()), 20, 60 * MINUTE).await?;
    let invalid_link = || AppError::BadRequest("this reset link is invalid or has expired".into());
    let mut tx = TenantTx::begin(&state.pool, TenantContext::default()).await?;
    let row: Option<ResetRow> = sqlx::query_as("SELECT * FROM auth_find_reset_token($1)")
        .bind(crypto::sha256(req.token.as_bytes()))
        .fetch_optional(tx.conn())
        .await?;
    tx.commit().await?;
    let row = row.filter(|r| r.used_at.is_none() && r.expires_at > Utc::now()).ok_or_else(invalid_link)?;

    let mut tx = TenantTx::begin(&state.pool, TenantContext::user_only(row.user_id)).await?;
    let email: String =
        sqlx::query_scalar("SELECT email FROM users WHERE id = $1").bind(row.user_id).fetch_one(tx.conn()).await?;
    if let Some(reason) = password::policy_violation(&req.new_password, &email) {
        return Err(invalid("new_password", reason));
    }
    let used = sqlx::query("UPDATE password_reset_tokens SET used_at = now() WHERE id = $1 AND used_at IS NULL")
        .bind(row.id)
        .execute(tx.conn())
        .await?
        .rows_affected();
    if used != 1 {
        return Err(invalid_link());
    }
    sqlx::query(
        "UPDATE users SET password_hash = $2, password_changed_at = now(), failed_login_count = 0, locked_until = NULL
          WHERE id = $1",
    )
    .bind(row.user_id)
    .bind(password::hash(&req.new_password))
    .execute(tx.conn())
    .await?;
    session::revoke_all(tx.conn(), row.user_id, None, "password_reset").await?;
    audit::record(
        tx.conn(),
        &AuditEvent::new("auth.password.reset", "user").by_user(row.user_id).resource(row.user_id).request(
            meta.request_id.clone(),
            meta.ip,
            meta.user_agent.clone(),
        ),
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
