//! The signed-in user's own account: profile, password, sessions, history.

use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::{
    audit::{self, AuditEvent},
    db::{TenantContext, TenantTx},
    error::{AppError, AppResult},
    http::{AppState, client::ClientMeta},
};

use super::{AuthUser, invalid, password, session};

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct UserProfile {
    pub id: Uuid,
    pub email: String,
    pub full_name: String,
    pub display_name: Option<String>,
    pub phone: Option<String>,
    pub avatar_url: Option<String>,
    pub locale: String,
    pub timezone: String,
    pub mfa_enabled: bool,
    pub is_platform_admin: bool,
    pub created_at: DateTime<Utc>,
}

pub async fn load_profile(conn: &mut PgConnection, user_id: Uuid) -> Result<UserProfile, AppError> {
    Ok(sqlx::query_as(
        "SELECT id, email, full_name, display_name, phone, avatar_url, locale, timezone, mfa_enabled,
                is_platform_admin, created_at
           FROM users WHERE id = $1",
    )
    .bind(user_id)
    .fetch_one(conn)
    .await?)
}

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct MembershipSummary {
    pub company_id: Uuid,
    pub company_name: String,
    pub company_slug: String,
    pub logo_url: Option<String>,
    pub brand_color: Option<String>,
    pub is_owner: bool,
    pub job_title: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Me {
    pub user: UserProfile,
    /// Companies the user can switch to.
    pub companies: Vec<MembershipSummary>,
}

/// The signed-in user and the companies they belong to.
#[utoipa::path(get, path = "/api/v1/me", tag = "account", security(("bearer" = [])), responses((status = 200, body = Me)))]
pub async fn me(State(state): State<AppState>, auth: AuthUser) -> AppResult<Json<Me>> {
    let mut tx = TenantTx::begin(&state.pool, TenantContext::user_only(auth.user_id)).await?;
    let user = load_profile(tx.conn(), auth.user_id).await?;
    let companies = sqlx::query_as(
        "SELECT c.id AS company_id, c.name AS company_name, c.slug AS company_slug, c.logo_url, c.brand_color,
                m.is_owner, m.job_title
           FROM company_memberships m JOIN companies c ON c.id = m.company_id
          WHERE m.user_id = $1 AND m.status = 'active' AND c.status = 'active' AND c.deleted_at IS NULL
          ORDER BY c.name",
    )
    .bind(auth.user_id)
    .fetch_all(tx.conn())
    .await?;
    tx.commit().await?;
    Ok(Json(Me { user, companies }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateProfile {
    pub full_name: Option<String>,
    /// Empty string clears it.
    pub display_name: Option<String>,
    pub phone: Option<String>,
    pub locale: Option<String>,
    /// IANA zone, e.g. `Asia/Kolkata`.
    pub timezone: Option<String>,
}

pub(crate) fn valid_timezone(tz: &str) -> bool {
    tz.len() <= 64
        && tz.split('/').all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || "_-+".contains(c)))
        && tz.chars().next().is_some_and(|c| c.is_ascii_uppercase())
}

/// Update the signed-in user's profile and preferences.
#[utoipa::path(patch, path = "/api/v1/me", tag = "account", security(("bearer" = [])), request_body = UpdateProfile,
    responses((status = 200, body = UserProfile), (status = 422)))]
pub async fn update_me(
    State(state): State<AppState>,
    auth: AuthUser,
    meta: ClientMeta,
    Json(req): Json<UpdateProfile>,
) -> AppResult<Json<UserProfile>> {
    let trim = |s: &Option<String>| s.as_ref().map(|v| v.trim().to_owned());
    let full_name = trim(&req.full_name);
    if full_name.as_ref().is_some_and(|n| n.is_empty() || n.chars().count() > 200) {
        return Err(invalid("full_name", "must be between 1 and 200 characters"));
    }
    let display_name = trim(&req.display_name);
    if display_name.as_ref().is_some_and(|n| n.chars().count() > 100) {
        return Err(invalid("display_name", "must be at most 100 characters"));
    }
    let phone = trim(&req.phone);
    if phone.as_ref().is_some_and(|p| {
        !p.is_empty() && (p.len() > 20 || !p.chars().all(|c| c.is_ascii_digit() || "+ -()".contains(c)))
    }) {
        return Err(invalid("phone", "must contain only digits, spaces and + - ( )"));
    }
    if req.locale.as_deref().is_some_and(|l| !["en", "gu", "hi"].contains(&l)) {
        return Err(invalid("locale", "must be one of en, gu, hi"));
    }
    if req.timezone.as_deref().is_some_and(|t| !valid_timezone(t)) {
        return Err(invalid("timezone", "must be an IANA time zone such as Asia/Kolkata"));
    }

    let mut tx = TenantTx::begin(&state.pool, TenantContext::user_only(auth.user_id)).await?;
    sqlx::query(
        "UPDATE users SET
            full_name    = COALESCE($2, full_name),
            display_name = CASE WHEN $3::text IS NULL THEN display_name ELSE NULLIF($3, '') END,
            phone        = CASE WHEN $4::text IS NULL THEN phone ELSE NULLIF($4, '') END,
            locale       = COALESCE($5, locale),
            timezone     = COALESCE($6, timezone)
          WHERE id = $1",
    )
    .bind(auth.user_id)
    .bind(full_name)
    .bind(display_name)
    .bind(phone)
    .bind(&req.locale)
    .bind(&req.timezone)
    .execute(tx.conn())
    .await?;
    audit::record(
        tx.conn(),
        &AuditEvent::new("account.profile.updated", "user").by_user(auth.user_id).resource(auth.user_id).request(
            meta.request_id,
            meta.ip,
            meta.user_agent,
        ),
    )
    .await?;
    let profile = load_profile(tx.conn(), auth.user_id).await?;
    tx.commit().await?;
    Ok(Json(profile))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ChangePassword {
    pub current_password: String,
    pub new_password: String,
}

/// Change password; every other session is signed out.
#[utoipa::path(post, path = "/api/v1/me/password", tag = "account", security(("bearer" = [])),
    request_body = ChangePassword, responses((status = 204), (status = 422)))]
pub async fn change_password(
    State(state): State<AppState>,
    auth: AuthUser,
    meta: ClientMeta,
    Json(req): Json<ChangePassword>,
) -> AppResult<StatusCode> {
    state.limiter.hit(&format!("pwchange:user:{}", auth.user_id), 10, std::time::Duration::from_secs(900)).await?;
    let mut tx = TenantTx::begin(&state.pool, TenantContext::user_only(auth.user_id)).await?;
    let (email, hash): (String, Option<String>) =
        sqlx::query_as("SELECT email, password_hash FROM users WHERE id = $1")
            .bind(auth.user_id)
            .fetch_one(tx.conn())
            .await?;
    if !hash.is_some_and(|h| password::verify(&req.current_password, &h)) {
        return Err(invalid("current_password", "is incorrect"));
    }
    if req.current_password == req.new_password {
        return Err(invalid("new_password", "must differ from the current password"));
    }
    if let Some(reason) = password::policy_violation(&req.new_password, &email) {
        return Err(invalid("new_password", reason));
    }
    sqlx::query("UPDATE users SET password_hash = $2, password_changed_at = now() WHERE id = $1")
        .bind(auth.user_id)
        .bind(password::hash(&req.new_password))
        .execute(tx.conn())
        .await?;
    session::revoke_all(tx.conn(), auth.user_id, Some(auth.session_id), "password_changed").await?;
    audit::record(
        tx.conn(),
        &AuditEvent::new("account.password.changed", "user").by_user(auth.user_id).resource(auth.user_id).request(
            meta.request_id,
            meta.ip,
            meta.user_agent,
        ),
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct SessionInfo {
    pub id: Uuid,
    pub user_agent: Option<String>,
    pub ip_address: Option<String>,
    pub created_at: DateTime<Utc>,
    pub last_seen_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    /// The session making this request.
    #[sqlx(default)]
    pub current: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SessionList {
    pub data: Vec<SessionInfo>,
}

/// Active sign-ins (devices) for this account.
#[utoipa::path(get, path = "/api/v1/me/sessions", tag = "account", security(("bearer" = [])),
    responses((status = 200, body = SessionList)))]
pub async fn list_sessions(State(state): State<AppState>, auth: AuthUser) -> AppResult<Json<SessionList>> {
    let mut tx = TenantTx::begin(&state.pool, TenantContext::user_only(auth.user_id)).await?;
    let data = sqlx::query_as(
        "SELECT id, user_agent, host(ip_address) AS ip_address, created_at, last_seen_at, expires_at, id = $2 AS current
           FROM sessions WHERE user_id = $1 AND status = 'active' AND expires_at > now()
          ORDER BY last_seen_at DESC",
    )
    .bind(auth.user_id)
    .bind(auth.session_id)
    .fetch_all(tx.conn())
    .await?;
    tx.commit().await?;
    Ok(Json(SessionList { data }))
}

/// Sign out one device.
#[utoipa::path(delete, path = "/api/v1/me/sessions/{id}", tag = "account", security(("bearer" = [])),
    params(("id" = Uuid, Path)), responses((status = 204), (status = 404)))]
pub async fn revoke_session(
    State(state): State<AppState>,
    auth: AuthUser,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
) -> AppResult<StatusCode> {
    let mut tx = TenantTx::begin(&state.pool, TenantContext::user_only(auth.user_id)).await?;
    if !session::revoke(tx.conn(), auth.user_id, id, "revoked_by_user").await? {
        return Err(AppError::NotFound);
    }
    audit::record(
        tx.conn(),
        &AuditEvent::new("auth.session.revoked", "session").by_user(auth.user_id).resource(id).request(
            meta.request_id,
            meta.ip,
            meta.user_agent,
        ),
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RevokedCount {
    pub revoked: u64,
}

/// Sign out every other device.
#[utoipa::path(post, path = "/api/v1/me/sessions/revoke-others", tag = "account", security(("bearer" = [])),
    responses((status = 200, body = RevokedCount)))]
pub async fn revoke_other_sessions(
    State(state): State<AppState>,
    auth: AuthUser,
    meta: ClientMeta,
) -> AppResult<Json<RevokedCount>> {
    let mut tx = TenantTx::begin(&state.pool, TenantContext::user_only(auth.user_id)).await?;
    let revoked = session::revoke_all(tx.conn(), auth.user_id, Some(auth.session_id), "revoked_by_user").await?;
    audit::record(
        tx.conn(),
        &AuditEvent::new("auth.session.revoked_others", "user")
            .by_user(auth.user_id)
            .resource(auth.user_id)
            .changes(serde_json::json!({ "revoked": revoked }))
            .request(meta.request_id, meta.ip, meta.user_agent),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(RevokedCount { revoked }))
}

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct LoginEvent {
    pub id: Uuid,
    pub success: bool,
    pub failure_reason: Option<String>,
    pub ip_address: Option<String>,
    pub user_agent: Option<String>,
    pub occurred_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct LoginEventList {
    pub data: Vec<LoginEvent>,
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct HistoryQuery {
    /// 1–100, default 50.
    pub limit: Option<i64>,
}

/// Recent sign-in attempts on this account.
#[utoipa::path(get, path = "/api/v1/me/login-history", tag = "account", security(("bearer" = [])),
    params(HistoryQuery), responses((status = 200, body = LoginEventList)))]
pub async fn login_history(
    State(state): State<AppState>,
    auth: AuthUser,
    Query(q): Query<HistoryQuery>,
) -> AppResult<Json<LoginEventList>> {
    let limit = q.limit.unwrap_or(50).clamp(1, 100);
    let mut tx = TenantTx::begin(&state.pool, TenantContext::user_only(auth.user_id)).await?;
    let data = sqlx::query_as(
        "SELECT id, success, failure_reason, host(ip_address) AS ip_address, user_agent, occurred_at
           FROM login_events WHERE user_id = $1 ORDER BY occurred_at DESC LIMIT $2",
    )
    .bind(auth.user_id)
    .bind(limit)
    .fetch_all(tx.conn())
    .await?;
    tx.commit().await?;
    Ok(Json(LoginEventList { data }))
}

#[cfg(test)]
mod tests {
    #[test]
    fn timezone_validation() {
        for ok in ["Asia/Kolkata", "America/Argentina/Buenos_Aires", "UTC", "Etc/GMT+5"] {
            assert!(super::valid_timezone(ok), "{ok}");
        }
        for bad in ["", "asia/kolkata", "Asia//X", "Asia/Kol kata", "../etc/passwd"] {
            assert!(!super::valid_timezone(bad), "{bad}");
        }
    }
}
