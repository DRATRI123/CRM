//! Personal API keys.
//!
//! A key is `crm_<prefix>_<secret>`. Only the SHA-256 of the whole key is
//! stored; the key itself is shown once. Requests carrying a key in
//! `Authorization: Bearer …` act as the key's owner, in the key's company
//! only, with the owner's current permissions (a read-only key also refuses
//! every method but GET and HEAD). Keys cannot reach account endpoints, the
//! assistant, or key / webhook / provider settings.

use std::time::Duration;

use axum::{
    Json,
    extract::{Path, Query, Request, State},
    http::{Method, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::{
    AppState,
    auth::{ApiKeyGrant, AuthUser, bearer, invalid},
    authz::catalog::{INTEGRATIONS_API_KEYS_CREATE, INTEGRATIONS_API_KEYS_MANAGE},
    company::{CompanyCtx, clean_required},
    crypto,
    error::{AppError, AppResult},
    http::client::ClientMeta,
};

pub const KEY_PREFIX: &str = "crm_";
/// Requests per minute per key.
pub const RATE_PER_MINUTE: u32 = 600;
pub const MAX_ACTIVE_PER_PERSON: i64 = 20;

fn hash(token: &str) -> String {
    hex::encode(crypto::sha256(token.as_bytes()))
}

/// Split `crm_<prefix>_<secret>`; `None` when it is not shaped like a key.
pub fn parse(token: &str) -> Option<(&str, &str)> {
    let rest = token.strip_prefix(KEY_PREFIX)?;
    let (prefix, secret) = rest.split_once('_')?;
    let ok_prefix = prefix.len() == 10 && prefix.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
    let ok_secret = (40..=64).contains(&secret.len())
        && secret.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    (ok_prefix && ok_secret).then_some((prefix, secret))
}

fn new_prefix() -> String {
    const ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    crypto::random_bytes::<10>().iter().map(|b| ALPHABET[(*b as usize) % ALPHABET.len()] as char).collect()
}

/// Middleware: turn a valid API key into an authenticated request.
pub async fn authenticate(State(state): State<AppState>, mut req: Request, next: Next) -> Response {
    let Some(token) = bearer(req.headers()).filter(|t| t.starts_with(KEY_PREFIX)).map(str::to_owned) else {
        return next.run(req).await;
    };
    let unauthorized = || AppError::Unauthorized("invalid, expired or revoked API key".into()).into_response();
    let Some((prefix, _)) = parse(&token) else { return unauthorized() };
    let row: Result<Option<(Uuid, Uuid, Uuid, bool)>, sqlx::Error> =
        sqlx::query_as("SELECT id, company_id, user_id, read_only FROM app_authenticate_api_key($1, $2)")
            .bind(prefix)
            .bind(hash(&token))
            .fetch_optional(&state.pool)
            .await;
    let (key_id, company_id, user_id, read_only) = match row {
        Ok(Some(r)) => r,
        Ok(None) => return unauthorized(),
        Err(e) => return AppError::from(e).into_response(),
    };
    if read_only && !matches!(*req.method(), Method::GET | Method::HEAD) {
        return AppError::Forbidden("this API key is read-only".into()).into_response();
    }
    if let Err(e) = state.limiter.hit(&format!("key:{key_id}"), RATE_PER_MINUTE, Duration::from_secs(60)).await {
        return e.into_response();
    }
    req.extensions_mut().insert(AuthUser { user_id, session_id: Uuid::nil() });
    req.extensions_mut().insert(ApiKeyGrant { key_id, company_id, read_only });
    next.run(req).await
}

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct ApiKey {
    pub id: Uuid,
    pub name: String,
    /// Shown as `crm_<prefix>_…`.
    pub prefix: String,
    pub read_only: bool,
    pub expires_at: Option<DateTime<Utc>>,
    pub last_used_at: Option<DateTime<Utc>>,
    pub revoked_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub user_id: Uuid,
    pub user_name: String,
    /// `active`, `expired` or `revoked`.
    pub status: String,
}

const SELECT: &str =
    "SELECT k.id, k.name, k.prefix, k.read_only, k.expires_at, k.last_used_at, k.revoked_at, k.created_at,
        k.user_id, coalesce(u.display_name, u.full_name) AS user_name,
        CASE WHEN k.revoked_at IS NOT NULL THEN 'revoked'
             WHEN k.expires_at IS NOT NULL AND k.expires_at <= now() THEN 'expired' ELSE 'active' END AS status
   FROM api_keys k JOIN users u ON u.id = k.user_id";

#[derive(Debug, Deserialize, IntoParams)]
pub struct KeyQuery {
    /// Everyone's keys (needs `integrations.api_keys.manage`).
    #[serde(default)]
    pub all: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct KeyList {
    pub items: Vec<ApiKey>,
    pub can_create: bool,
    pub can_manage: bool,
}

#[utoipa::path(get, path = "/api/v1/api-keys", tag = "integrations", security(("bearer" = [])),
    params(KeyQuery, ("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 200, body = KeyList), (status = 403)))]
pub async fn list(mut ctx: CompanyCtx, Query(q): Query<KeyQuery>) -> AppResult<Json<KeyList>> {
    ctx.require_signed_in()?;
    let can_create = ctx.principal.decide(&INTEGRATIONS_API_KEYS_CREATE).is_allowed();
    let can_manage = ctx.principal.decide(&INTEGRATIONS_API_KEYS_MANAGE).is_allowed();
    if q.all && !can_manage {
        ctx.principal.require(&INTEGRATIONS_API_KEYS_MANAGE)?;
    }
    let items: Vec<ApiKey> = sqlx::query_as(&format!(
        "{SELECT} WHERE ($1 OR k.user_id = $2) ORDER BY (k.revoked_at IS NULL) DESC, k.created_at DESC LIMIT 500"
    ))
    .bind(q.all)
    .bind(ctx.user.user_id)
    .fetch_all(ctx.tx.conn())
    .await?;
    ctx.commit().await?;
    Ok(Json(KeyList { items, can_create, can_manage }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateKey {
    pub name: String,
    /// Default true: only GET and HEAD requests.
    #[serde(default = "yes")]
    pub read_only: bool,
    /// 1–730 days; omit for a key that does not expire.
    #[serde(default)]
    pub expires_in_days: Option<u32>,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CreatedKey {
    pub key: ApiKey,
    /// The full key. It is shown only this once.
    pub token: String,
}

#[utoipa::path(post, path = "/api/v1/api-keys", tag = "integrations", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")), request_body = CreateKey,
    responses((status = 201, body = CreatedKey), (status = 403), (status = 422)))]
pub async fn create(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Json(req): Json<CreateKey>,
) -> AppResult<(StatusCode, Json<CreatedKey>)> {
    ctx.require_signed_in()?;
    ctx.principal.require(&INTEGRATIONS_API_KEYS_CREATE)?;
    let name = clean_required("name", &req.name, 80)?;
    if let Some(d) = req.expires_in_days
        && !(1..=730).contains(&d)
    {
        return Err(invalid("expires_in_days", "choose 1–730 days, or no expiry"));
    }
    let active: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM api_keys WHERE user_id = $1 AND revoked_at IS NULL
            AND (expires_at IS NULL OR expires_at > now())",
    )
    .bind(ctx.user.user_id)
    .fetch_one(ctx.tx.conn())
    .await?;
    if active >= MAX_ACTIVE_PER_PERSON {
        return Err(invalid("name", "you already have 20 active keys; revoke one first"));
    }
    let prefix = new_prefix();
    let token = format!("{KEY_PREFIX}{prefix}_{}", crypto::random_token(32));
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO api_keys (company_id, user_id, name, prefix, secret_hash, read_only, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6, now() + make_interval(days => $7)) RETURNING id",
    )
    .bind(ctx.company_id())
    .bind(ctx.user.user_id)
    .bind(&name)
    .bind(&prefix)
    .bind(hash(&token))
    .bind(req.read_only)
    .bind(req.expires_in_days.map(|d| d as i32))
    .fetch_one(ctx.tx.conn())
    .await?;
    ctx.audit(
        &meta,
        "integrations.api_key.created",
        "api_key",
        id,
        json!({ "name": name, "prefix": prefix, "read_only": req.read_only, "expires_in_days": req.expires_in_days }),
    )
    .await?;
    let key: ApiKey = sqlx::query_as(&format!("{SELECT} WHERE k.id = $1")).bind(id).fetch_one(ctx.tx.conn()).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(CreatedKey { key, token })))
}

/// Revoke a key: your own, or anyone's with `integrations.api_keys.manage`.
#[utoipa::path(post, path = "/api/v1/api-keys/{id}/revoke", tag = "integrations", security(("bearer" = [])),
    params(("id" = Uuid, Path), ("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 200, body = ApiKey), (status = 403), (status = 404)))]
pub async fn revoke(mut ctx: CompanyCtx, meta: ClientMeta, Path(id): Path<Uuid>) -> AppResult<Json<ApiKey>> {
    ctx.require_signed_in()?;
    let owner: Uuid = sqlx::query_scalar("SELECT user_id FROM api_keys WHERE id = $1")
        .bind(id)
        .fetch_optional(ctx.tx.conn())
        .await?
        .ok_or(AppError::NotFound)?;
    if owner != ctx.user.user_id {
        ctx.principal.require(&INTEGRATIONS_API_KEYS_MANAGE)?;
    }
    let changed =
        sqlx::query("UPDATE api_keys SET revoked_at = now(), revoked_by = $2 WHERE id = $1 AND revoked_at IS NULL")
            .bind(id)
            .bind(ctx.user.user_id)
            .execute(ctx.tx.conn())
            .await?
            .rows_affected();
    if changed > 0 {
        ctx.audit(&meta, "integrations.api_key.revoked", "api_key", id, json!({ "owner_user_id": owner })).await?;
    }
    let key: ApiKey = sqlx::query_as(&format!("{SELECT} WHERE k.id = $1")).bind(id).fetch_one(ctx.tx.conn()).await?;
    ctx.commit().await?;
    Ok(Json(key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_recognised() {
        let p = new_prefix();
        assert_eq!(p.len(), 10);
        let token = format!("{KEY_PREFIX}{p}_{}", crypto::random_token(32));
        assert_eq!(parse(&token).map(|(a, _)| a), Some(p.as_str()));
        for bad in
            ["crm_short_x", "crm_ABCDEFGHIJ_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "eyJhbGciOi.x.y", "crm_"]
        {
            assert!(parse(bad).is_none(), "{bad}");
        }
    }
}
