//! Session lifecycle: create on login, rotate on refresh (with reuse
//! detection), revoke on logout / password change.

use chrono::{DateTime, Duration, Utc};
use serde::Serialize;
use sqlx::PgConnection;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    audit::{self, AuditEvent},
    config::AuthConfig,
    crypto,
    db::{TenantContext, TenantTx},
    error::AppError,
    http::client::ClientMeta,
};

use super::jwt;

/// Tokens handed to the client after login or refresh.
pub struct IssuedTokens {
    pub access_token: String,
    pub refresh_token: String,
    pub session_id: Uuid,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AccessToken {
    pub access_token: String,
    #[schema(example = "Bearer")]
    pub token_type: &'static str,
    /// Seconds until the access token expires.
    pub expires_in: i64,
}

impl AccessToken {
    pub fn new(token: String, cfg: &AuthConfig) -> Self {
        Self { access_token: token, token_type: "Bearer", expires_in: cfg.access_ttl_secs }
    }
}

/// Create a new signed-in session. `conn` must be scoped to `user_id`.
pub async fn create(
    conn: &mut PgConnection,
    cfg: &AuthConfig,
    user_id: Uuid,
    meta: &ClientMeta,
) -> Result<IssuedTokens, AppError> {
    let session_id = Uuid::now_v7();
    let expires_at = Utc::now() + Duration::days(cfg.session_ttl_days);
    sqlx::query(
        "INSERT INTO sessions (id, user_id, user_agent, ip_address, expires_at) VALUES ($1, $2, $3, $4::inet, $5)",
    )
    .bind(session_id)
    .bind(user_id)
    .bind(&meta.user_agent)
    .bind(meta.ip.map(|i| i.to_string()))
    .bind(expires_at)
    .execute(&mut *conn)
    .await?;
    let refresh_token = insert_refresh_token(conn, session_id, user_id, expires_at).await?;
    sqlx::query("UPDATE users SET last_login_at = now(), failed_login_count = 0, locked_until = NULL WHERE id = $1")
        .bind(user_id)
        .execute(&mut *conn)
        .await?;
    record_login(conn, Some(user_id), "", true, None, meta).await?;
    // While the server has no administrator, its oldest account becomes one.
    let claimed: bool =
        sqlx::query_scalar("SELECT auth_claim_first_admin($1)").bind(user_id).fetch_one(&mut *conn).await?;
    if claimed {
        tracing::info!(%user_id, "first platform administrator");
    }
    audit::record(
        conn,
        &AuditEvent::new("auth.session.created", "session").by_user(user_id).resource(session_id).request(
            meta.request_id.clone(),
            meta.ip,
            meta.user_agent.clone(),
        ),
    )
    .await?;
    Ok(IssuedTokens {
        access_token: jwt::issue(
            &cfg.jwt_secret,
            jwt::TokenKind::Access,
            user_id,
            Some(session_id),
            cfg.access_ttl_secs,
        ),
        refresh_token,
        session_id,
    })
}

async fn insert_refresh_token(
    conn: &mut PgConnection,
    session_id: Uuid,
    user_id: Uuid,
    expires_at: DateTime<Utc>,
) -> Result<String, AppError> {
    let token = crypto::random_token(32);
    sqlx::query(
        "INSERT INTO refresh_tokens (id, session_id, user_id, token_hash, expires_at) VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(Uuid::now_v7())
    .bind(session_id)
    .bind(user_id)
    .bind(crypto::sha256(token.as_bytes()))
    .bind(expires_at)
    .execute(conn)
    .await?;
    Ok(token)
}

#[derive(sqlx::FromRow)]
struct TokenRow {
    token_id: Uuid,
    session_id: Uuid,
    user_id: Uuid,
    token_status: String,
    token_expires_at: DateTime<Utc>,
    session_status: String,
    session_expires_at: DateTime<Utc>,
}

/// Exchange a refresh token for a new access + refresh token pair.
///
/// Presenting a token that was already used means it was copied: the whole
/// session is revoked so both the thief and the victim must sign in again.
pub async fn rotate(
    pool: &sqlx::PgPool,
    cfg: &AuthConfig,
    refresh_token: &str,
    meta: &ClientMeta,
) -> Result<IssuedTokens, AppError> {
    let expired = || AppError::Unauthorized("session has ended; sign in again".into());
    let hash = crypto::sha256(refresh_token.as_bytes());
    let row: TokenRow = {
        let mut tx = TenantTx::begin(pool, TenantContext::default()).await?;
        let row =
            sqlx::query_as("SELECT * FROM auth_find_refresh_token($1)").bind(&hash).fetch_optional(tx.conn()).await?;
        tx.commit().await?;
        row.ok_or_else(expired)?
    };

    let mut tx = TenantTx::begin(pool, TenantContext::user_only(row.user_id)).await?;
    if row.token_status != "active" {
        if row.session_status == "active" {
            revoke(tx.conn(), row.user_id, row.session_id, "refresh_token_reuse").await?;
            audit::record(
                tx.conn(),
                &AuditEvent::new("auth.refresh_token.reuse_detected", "session")
                    .by_user(row.user_id)
                    .resource(row.session_id)
                    .request(meta.request_id.clone(), meta.ip, meta.user_agent.clone()),
            )
            .await?;
            tx.commit().await?;
            tracing::warn!(session_id = %row.session_id, "refresh token reuse detected; session revoked");
        }
        return Err(expired());
    }
    let now = Utc::now();
    if row.session_status != "active" || row.session_expires_at <= now || row.token_expires_at <= now {
        return Err(expired());
    }
    // Atomically consume the token; losing a race counts as reuse.
    let consumed =
        sqlx::query("UPDATE refresh_tokens SET status = 'used', used_at = now() WHERE id = $1 AND status = 'active'")
            .bind(row.token_id)
            .execute(tx.conn())
            .await?
            .rows_affected();
    if consumed != 1 {
        return Err(expired());
    }
    let user_active: bool = sqlx::query_scalar("SELECT status = 'active' FROM users WHERE id = $1")
        .bind(row.user_id)
        .fetch_one(tx.conn())
        .await?;
    if !user_active {
        return Err(expired());
    }
    let refresh_token = insert_refresh_token(tx.conn(), row.session_id, row.user_id, row.session_expires_at).await?;
    sqlx::query("UPDATE sessions SET last_seen_at = now(), ip_address = COALESCE($2::inet, ip_address) WHERE id = $1")
        .bind(row.session_id)
        .bind(meta.ip.map(|i| i.to_string()))
        .execute(tx.conn())
        .await?;
    tx.commit().await?;
    Ok(IssuedTokens {
        access_token: jwt::issue(
            &cfg.jwt_secret,
            jwt::TokenKind::Access,
            row.user_id,
            Some(row.session_id),
            cfg.access_ttl_secs,
        ),
        refresh_token,
        session_id: row.session_id,
    })
}

/// Find the session a refresh token belongs to (for logout via cookie).
pub async fn session_for_refresh_token(pool: &sqlx::PgPool, token: &str) -> Result<Option<(Uuid, Uuid)>, AppError> {
    let mut tx = TenantTx::begin(pool, TenantContext::default()).await?;
    let row: Option<(Uuid, Uuid)> = sqlx::query_as("SELECT user_id, session_id FROM auth_find_refresh_token($1)")
        .bind(crypto::sha256(token.as_bytes()))
        .fetch_optional(tx.conn())
        .await?;
    tx.commit().await?;
    Ok(row)
}

/// Revoke one session and every refresh token in it.
pub async fn revoke(conn: &mut PgConnection, user_id: Uuid, session_id: Uuid, reason: &str) -> Result<bool, AppError> {
    let n = sqlx::query(
        "UPDATE sessions SET status = 'revoked', revoked_at = now(), revoke_reason = $3
          WHERE id = $1 AND user_id = $2 AND status = 'active'",
    )
    .bind(session_id)
    .bind(user_id)
    .bind(reason)
    .execute(&mut *conn)
    .await?
    .rows_affected();
    sqlx::query("UPDATE refresh_tokens SET status = 'revoked' WHERE session_id = $1 AND status = 'active'")
        .bind(session_id)
        .execute(conn)
        .await?;
    Ok(n == 1)
}

/// Revoke all of a user's sessions except `keep`.
pub async fn revoke_all(
    conn: &mut PgConnection,
    user_id: Uuid,
    keep: Option<Uuid>,
    reason: &str,
) -> Result<u64, AppError> {
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "UPDATE sessions SET status = 'revoked', revoked_at = now(), revoke_reason = $3
          WHERE user_id = $1 AND status = 'active' AND id IS DISTINCT FROM $2
          RETURNING id",
    )
    .bind(user_id)
    .bind(keep)
    .bind(reason)
    .fetch_all(&mut *conn)
    .await?;
    sqlx::query("UPDATE refresh_tokens SET status = 'revoked' WHERE session_id = ANY($1) AND status = 'active'")
        .bind(&ids)
        .execute(conn)
        .await?;
    Ok(ids.len() as u64)
}

pub async fn record_login(
    conn: &mut PgConnection,
    user_id: Option<Uuid>,
    email: &str,
    success: bool,
    failure_reason: Option<&str>,
    meta: &ClientMeta,
) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO login_events (id, user_id, email_attempted, success, failure_reason, ip_address, user_agent)
         VALUES ($1, $2, COALESCE(NULLIF($3, ''), (SELECT email FROM users WHERE id = $2), ''), $4, $5, $6::inet, $7)",
    )
    .bind(Uuid::now_v7())
    .bind(user_id)
    .bind(email)
    .bind(success)
    .bind(failure_reason)
    .bind(meta.ip.map(|i| i.to_string()))
    .bind(&meta.user_agent)
    .execute(conn)
    .await?;
    Ok(())
}
