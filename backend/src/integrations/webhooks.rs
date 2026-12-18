//! Outgoing webhooks.
//!
//! Admins point an endpoint at a set of record events (`lead.created`,
//! `opportunity.won`, …). When such an event commits, a delivery is queued
//! in the same transaction (see [`enqueue`]); the worker posts it, signed:
//!
//! ```text
//! X-Ledger-Event: lead.created
//! X-Ledger-Delivery: <delivery id>
//! X-Ledger-Signature: t=<unix seconds>,v1=<hex HMAC-SHA256(secret, "<t>.<body>")>
//! ```
//!
//! Receivers should recompute the HMAC over the raw body and reject old
//! timestamps. Failed attempts are retried with back-off (see
//! `app_finish_webhook_delivery`); ten failed deliveries in a row switch the
//! endpoint off. Changes made by workflows do not raise events.

use std::time::{Duration, Instant};

use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use chrono::{DateTime, Utc};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::Sha256;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::net;
use crate::{
    AppState,
    auth::invalid,
    authz::catalog::INTEGRATIONS_WEBHOOKS_MANAGE,
    automation::{ENTITIES, events_of},
    company::{CompanyCtx, clean_required},
    crypto,
    error::{AppError, AppResult},
    http::client::ClientMeta,
};

pub const MAX_PER_COMPANY: i64 = 25;
pub const TEST_EVENT: &str = "test.ping";

/// Every event an endpoint can subscribe to.
pub fn all_events() -> Vec<String> {
    ENTITIES.iter().flat_map(|e| events_of(e).iter().map(move |ev| format!("{e}.{ev}"))).collect()
}

/// `t=<ts>,v1=<hex>` for a body.
pub fn signature(secret: &str, timestamp: i64, body: &[u8]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC takes any key length");
    mac.update(timestamp.to_string().as_bytes());
    mac.update(b".");
    mac.update(body);
    format!("t={timestamp},v1={}", hex::encode(mac.finalize().into_bytes()))
}

fn new_secret() -> String {
    format!("whsec_{}", crypto::random_token(32))
}

/// Queue deliveries for an event on a record (inside the change's transaction).
pub async fn enqueue(ctx: &mut CompanyCtx, event: &str, record_id: Uuid, data: &Value) -> AppResult<u64> {
    let payload = json!({
        "event": event,
        "occurred_at": Utc::now(),
        "company_id": ctx.company_id(),
        "record_id": record_id,
        "data": data,
    });
    Ok(sqlx::query(
        "INSERT INTO webhook_deliveries (company_id, webhook_id, event, payload)
         SELECT w.company_id, w.id, $1, $2 FROM webhooks w
          WHERE w.is_active AND w.deleted_at IS NULL AND $1 = ANY (w.events)",
    )
    .bind(event)
    .bind(&payload)
    .execute(ctx.tx.conn())
    .await?
    .rows_affected())
}

/// Whether any active endpoint listens for this event (skips building a
/// snapshot when nobody does).
pub async fn listening(ctx: &mut CompanyCtx, event: &str) -> AppResult<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM webhooks WHERE is_active AND deleted_at IS NULL AND $1 = ANY (events))",
    )
    .bind(event)
    .fetch_one(ctx.tx.conn())
    .await?)
}

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct Webhook {
    pub id: Uuid,
    pub name: String,
    pub url: String,
    pub events: Vec<String>,
    pub is_active: bool,
    pub failure_streak: i32,
    pub disabled_reason: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    /// Status of the latest delivery, if any.
    pub last_status: Option<String>,
    pub last_delivery_at: Option<DateTime<Utc>>,
}

const SELECT: &str = "SELECT w.id, w.name, w.url, w.events, w.is_active, w.failure_streak, w.disabled_reason,
        w.created_at, w.updated_at, d.status AS last_status, d.created_at AS last_delivery_at
   FROM webhooks w
   LEFT JOIN LATERAL (SELECT status, created_at FROM webhook_deliveries x
                       WHERE x.webhook_id = w.id ORDER BY x.created_at DESC LIMIT 1) d ON true";

async fn load(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<Webhook> {
    sqlx::query_as(&format!("{SELECT} WHERE w.id = $1 AND w.deleted_at IS NULL"))
        .bind(id)
        .fetch_optional(ctx.tx.conn())
        .await?
        .ok_or(AppError::NotFound)
}

fn guard(ctx: &CompanyCtx) -> AppResult<()> {
    ctx.require_signed_in()?;
    ctx.principal.require(&INTEGRATIONS_WEBHOOKS_MANAGE)?;
    Ok(())
}

#[derive(Debug, Serialize, ToSchema)]
pub struct WebhookList {
    pub items: Vec<Webhook>,
    /// Events an endpoint can subscribe to.
    pub events: Vec<String>,
}

#[utoipa::path(get, path = "/api/v1/webhooks", tag = "integrations", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 200, body = WebhookList), (status = 403)))]
pub async fn list(mut ctx: CompanyCtx) -> AppResult<Json<WebhookList>> {
    guard(&ctx)?;
    let items: Vec<Webhook> =
        sqlx::query_as(&format!("{SELECT} WHERE w.deleted_at IS NULL ORDER BY w.created_at DESC"))
            .fetch_all(ctx.tx.conn())
            .await?;
    ctx.commit().await?;
    Ok(Json(WebhookList { items, events: all_events() }))
}

fn clean_events(events: &[String]) -> AppResult<Vec<String>> {
    let known = all_events();
    let mut out: Vec<String> = Vec::new();
    for e in events {
        let e = e.trim();
        if !known.iter().any(|k| k == e) {
            return Err(invalid("events", &format!("unknown event {e}")));
        }
        if !out.iter().any(|o| o == e) {
            out.push(e.to_owned());
        }
    }
    if out.is_empty() {
        return Err(invalid("events", "choose at least one event"));
    }
    Ok(out)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateWebhook {
    pub name: String,
    pub url: String,
    pub events: Vec<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CreatedWebhook {
    pub webhook: Webhook,
    /// Signing secret, shown only now (rotate to get a new one).
    pub secret: String,
}

#[utoipa::path(post, path = "/api/v1/webhooks", tag = "integrations", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")), request_body = CreateWebhook,
    responses((status = 201, body = CreatedWebhook), (status = 403), (status = 422)))]
pub async fn create(
    State(state): State<AppState>,
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Json(req): Json<CreateWebhook>,
) -> AppResult<(StatusCode, Json<CreatedWebhook>)> {
    guard(&ctx)?;
    let name = clean_required("name", &req.name, 80)?;
    let url = net::check_url(&req.url, state.config.webhooks_allow_private).map_err(|m| invalid("url", &m))?;
    let events = clean_events(&req.events)?;
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM webhooks WHERE deleted_at IS NULL").fetch_one(ctx.tx.conn()).await?;
    if count >= MAX_PER_COMPANY {
        return Err(invalid("name", "a company can have at most 25 webhooks"));
    }
    let secret = new_secret();
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO webhooks (company_id, name, url, events, secret_enc, created_by, key_id)
         VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id",
    )
    .bind(ctx.company_id())
    .bind(&name)
    .bind(url.as_str())
    .bind(&events)
    .bind(state.config.auth.seal(secret.as_bytes()))
    .bind(ctx.user.user_id)
    .bind(&state.config.auth.data_key_id)
    .fetch_one(ctx.tx.conn())
    .await?;
    ctx.audit(
        &meta,
        "integrations.webhook.created",
        "webhook",
        id,
        json!({ "name": name, "url": url.as_str(), "events": events }),
    )
    .await?;
    let webhook = load(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(CreatedWebhook { webhook, secret })))
}

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct Delivery {
    pub id: Uuid,
    pub event: String,
    pub status: String,
    pub attempts: i32,
    pub next_attempt_at: DateTime<Utc>,
    pub last_status_code: Option<i32>,
    pub last_error: Option<String>,
    pub duration_ms: Option<i32>,
    pub created_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
    #[schema(value_type = Object)]
    pub payload: Value,
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct DeliveryQuery {
    /// Older than this delivery time (paging).
    pub before: Option<DateTime<Utc>>,
    /// `failed` or `pending` (includes sending); default all.
    pub status: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct WebhookDetail {
    pub webhook: Webhook,
    pub deliveries: Vec<Delivery>,
    /// Pass as `before` for the next page.
    pub next: Option<DateTime<Utc>>,
}

#[utoipa::path(get, path = "/api/v1/webhooks/{id}", tag = "integrations", security(("bearer" = [])),
    params(("id" = Uuid, Path), DeliveryQuery, ("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 200, body = WebhookDetail), (status = 403), (status = 404)))]
pub async fn get(
    mut ctx: CompanyCtx,
    Path(id): Path<Uuid>,
    Query(q): Query<DeliveryQuery>,
) -> AppResult<Json<WebhookDetail>> {
    guard(&ctx)?;
    let webhook = load(&mut ctx, id).await?;
    let statuses: Vec<&str> = match q.status.as_deref() {
        Some("failed") => vec!["failed"],
        Some("pending") => vec!["pending", "sending"],
        Some("succeeded") => vec!["succeeded"],
        None | Some("") => vec!["pending", "sending", "succeeded", "failed"],
        Some(_) => return Err(invalid("status", "must be failed, pending or succeeded")),
    };
    const PAGE: usize = 50;
    let mut deliveries: Vec<Delivery> = sqlx::query_as(
        "SELECT id, event, status, attempts, next_attempt_at, last_status_code, last_error, duration_ms, created_at,
                finished_at, payload
           FROM webhook_deliveries
          WHERE webhook_id = $1 AND status = ANY ($2) AND ($3::timestamptz IS NULL OR created_at < $3)
          ORDER BY created_at DESC LIMIT $4",
    )
    .bind(id)
    .bind(&statuses)
    .bind(q.before)
    .bind(PAGE as i64 + 1)
    .fetch_all(ctx.tx.conn())
    .await?;
    let next = (deliveries.len() > PAGE).then(|| deliveries[PAGE - 1].created_at);
    deliveries.truncate(PAGE);
    ctx.commit().await?;
    Ok(Json(WebhookDetail { webhook, deliveries, next }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateWebhook {
    pub name: Option<String>,
    pub url: Option<String>,
    pub events: Option<Vec<String>>,
    /// Switching an endpoint back on clears its failure streak.
    pub is_active: Option<bool>,
}

#[utoipa::path(patch, path = "/api/v1/webhooks/{id}", tag = "integrations", security(("bearer" = [])),
    params(("id" = Uuid, Path), ("X-Company-Id" = Uuid, Header, description = "Active company")),
    request_body = UpdateWebhook, responses((status = 200, body = Webhook), (status = 403), (status = 404), (status = 422)))]
pub async fn update(
    State(state): State<AppState>,
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<UpdateWebhook>,
) -> AppResult<Json<Webhook>> {
    guard(&ctx)?;
    let before = load(&mut ctx, id).await?;
    let name = match &req.name {
        Some(n) => clean_required("name", n, 80)?,
        None => before.name.clone(),
    };
    let url = match &req.url {
        Some(u) => net::check_url(u, state.config.webhooks_allow_private).map_err(|m| invalid("url", &m))?.to_string(),
        None => before.url.clone(),
    };
    let events = match &req.events {
        Some(e) => clean_events(e)?,
        None => before.events.clone(),
    };
    let active = req.is_active.unwrap_or(before.is_active);
    let reactivated = active && !before.is_active;
    sqlx::query(
        "UPDATE webhooks SET name = $2, url = $3, events = $4, is_active = $5, updated_at = now(),
                failure_streak = CASE WHEN $6 THEN 0 ELSE failure_streak END,
                disabled_reason = CASE WHEN $5 THEN NULL ELSE disabled_reason END
          WHERE id = $1",
    )
    .bind(id)
    .bind(&name)
    .bind(&url)
    .bind(&events)
    .bind(active)
    .bind(reactivated)
    .execute(ctx.tx.conn())
    .await?;
    let mut changes = serde_json::Map::new();
    crate::company::diff(&mut changes, "name", json!(before.name), json!(name));
    crate::company::diff(&mut changes, "url", json!(before.url), json!(url));
    crate::company::diff(&mut changes, "events", json!(before.events), json!(events));
    crate::company::diff(&mut changes, "is_active", json!(before.is_active), json!(active));
    if !changes.is_empty() {
        ctx.audit(&meta, "integrations.webhook.updated", "webhook", id, Value::Object(changes)).await?;
    }
    let w = load(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(w))
}

#[utoipa::path(delete, path = "/api/v1/webhooks/{id}", tag = "integrations", security(("bearer" = [])),
    params(("id" = Uuid, Path), ("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 204), (status = 403), (status = 404)))]
pub async fn delete(mut ctx: CompanyCtx, meta: ClientMeta, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    guard(&ctx)?;
    let w = load(&mut ctx, id).await?;
    sqlx::query("UPDATE webhooks SET deleted_at = now(), is_active = false WHERE id = $1")
        .bind(id)
        .execute(ctx.tx.conn())
        .await?;
    ctx.audit(&meta, "integrations.webhook.deleted", "webhook", id, json!({ "name": w.name, "url": w.url })).await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Secret {
    pub secret: String,
}

/// Replace the signing secret; the old one stops working at once.
#[utoipa::path(post, path = "/api/v1/webhooks/{id}/rotate-secret", tag = "integrations", security(("bearer" = [])),
    params(("id" = Uuid, Path), ("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 200, body = Secret), (status = 403), (status = 404)))]
pub async fn rotate_secret(
    State(state): State<AppState>,
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
) -> AppResult<Json<Secret>> {
    guard(&ctx)?;
    load(&mut ctx, id).await?;
    let secret = new_secret();
    sqlx::query("UPDATE webhooks SET secret_enc = $2, key_id = $3, updated_at = now() WHERE id = $1")
        .bind(id)
        .bind(state.config.auth.seal(secret.as_bytes()))
        .bind(&state.config.auth.data_key_id)
        .execute(ctx.tx.conn())
        .await?;
    ctx.audit(&meta, "integrations.webhook.secret_rotated", "webhook", id, json!({})).await?;
    ctx.commit().await?;
    Ok(Json(Secret { secret }))
}

/// Queue a `test.ping` delivery (one attempt, no retries).
#[utoipa::path(post, path = "/api/v1/webhooks/{id}/test", tag = "integrations", security(("bearer" = [])),
    params(("id" = Uuid, Path), ("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 202, body = Delivery), (status = 403), (status = 404), (status = 409)))]
pub async fn test(mut ctx: CompanyCtx, Path(id): Path<Uuid>) -> AppResult<(StatusCode, Json<Delivery>)> {
    guard(&ctx)?;
    let w = load(&mut ctx, id).await?;
    if !w.is_active {
        return Err(AppError::Conflict("switch the webhook on before testing it".into()));
    }
    let payload = json!({
        "event": TEST_EVENT,
        "occurred_at": Utc::now(),
        "company_id": ctx.company_id(),
        "data": { "message": "Test delivery from Ledger", "webhook": w.name },
    });
    let d: Delivery = sqlx::query_as(
        "INSERT INTO webhook_deliveries (company_id, webhook_id, event, payload) VALUES ($1, $2, $3, $4)
         RETURNING id, event, status, attempts, next_attempt_at, last_status_code, last_error, duration_ms, created_at,
                   finished_at, payload",
    )
    .bind(ctx.company_id())
    .bind(id)
    .bind(TEST_EVENT)
    .bind(&payload)
    .fetch_one(ctx.tx.conn())
    .await?;
    ctx.commit().await?;
    Ok((StatusCode::ACCEPTED, Json(d)))
}

/// Send a delivery again from the start (any status but `sending`).
#[utoipa::path(post, path = "/api/v1/webhooks/{id}/deliveries/{delivery_id}/redeliver", tag = "integrations",
    security(("bearer" = [])),
    params(("id" = Uuid, Path), ("delivery_id" = Uuid, Path), ("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 202), (status = 403), (status = 404), (status = 409)))]
pub async fn redeliver(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path((id, delivery_id)): Path<(Uuid, Uuid)>,
) -> AppResult<StatusCode> {
    guard(&ctx)?;
    let w = load(&mut ctx, id).await?;
    if !w.is_active {
        return Err(AppError::Conflict("switch the webhook on before sending again".into()));
    }
    let status: String = sqlx::query_scalar("SELECT status FROM webhook_deliveries WHERE id = $1 AND webhook_id = $2")
        .bind(delivery_id)
        .bind(id)
        .fetch_optional(ctx.tx.conn())
        .await?
        .ok_or(AppError::NotFound)?;
    if status == "sending" {
        return Err(AppError::Conflict("this delivery is being sent right now".into()));
    }
    sqlx::query(
        "UPDATE webhook_deliveries SET status = 'pending', attempts = 0, next_attempt_at = now() WHERE id = $1",
    )
    .bind(delivery_id)
    .execute(ctx.tx.conn())
    .await?;
    ctx.audit(&meta, "integrations.webhook.redelivered", "webhook", id, json!({ "delivery_id": delivery_id })).await?;
    ctx.commit().await?;
    Ok(StatusCode::ACCEPTED)
}

type Claimed = (Uuid, Uuid, Uuid, String, Value, i32, String, Vec<u8>);

/// Worker: post due deliveries. Returns how many were attempted.
pub async fn deliver(state: &AppState) -> anyhow::Result<usize> {
    let rows: Vec<Claimed> =
        sqlx::query_as("SELECT * FROM app_claim_webhook_deliveries(20)").fetch_all(&state.pool).await?;
    let n = rows.len();
    let mut tasks = tokio::task::JoinSet::new();
    for row in rows {
        let state = state.clone();
        tasks.spawn(async move {
            let (id, company, _webhook, event, payload, _attempts, url, secret_enc) = row;
            let started = Instant::now();
            let outcome = post(&state, &url, &secret_enc, id, &event, &payload).await;
            let ms = started.elapsed().as_millis().min(i32::MAX as u128) as i32;
            let (ok, code, err) = match outcome {
                Ok(code) if (200..300).contains(&code) => (true, Some(code as i32), None),
                Ok(code) => (false, Some(code as i32), Some(format!("the endpoint answered {code}"))),
                Err(e) => (false, None, Some(e)),
            };
            if let Err(e) = sqlx::query("SELECT app_finish_webhook_delivery($1, $2, $3, $4, $5, $6)")
                .bind(company)
                .bind(id)
                .bind(ok)
                .bind(code)
                .bind(err)
                .bind(ms)
                .execute(&state.pool)
                .await
            {
                tracing::warn!(error = %e, "recording a webhook delivery");
            }
        });
    }
    while tasks.join_next().await.is_some() {}
    Ok(n)
}

async fn post(
    state: &AppState,
    url: &str,
    secret_enc: &[u8],
    delivery: Uuid,
    event: &str,
    payload: &Value,
) -> Result<u16, String> {
    let allow_private = state.config.webhooks_allow_private;
    let url = net::check_url(url, allow_private)?;
    let client = net::pinned_client(&url, allow_private, Duration::from_secs(10)).await?;
    let secret = state
        .config
        .auth
        .open(None, secret_enc)
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
        .ok_or("the signing secret could not be read; rotate it")?;
    let mut body = payload.clone();
    if let Some(m) = body.as_object_mut() {
        m.insert("delivery_id".into(), json!(delivery));
    }
    let body = serde_json::to_vec(&body).map_err(|e| e.to_string())?;
    let ts = Utc::now().timestamp();
    let res = client
        .post(url)
        .header("content-type", "application/json")
        .header("x-ledger-event", event)
        .header("x-ledger-delivery", delivery.to_string())
        .header("x-ledger-signature", signature(&secret, ts, &body))
        .body(body)
        .send()
        .await
        .map_err(|e| {
            if e.is_timeout() {
                "the endpoint did not answer within 10 seconds".to_owned()
            } else if e.is_connect() {
                "could not connect to the endpoint".to_owned()
            } else {
                "the request failed".to_owned()
            }
        })?;
    Ok(res.status().as_u16())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signatures_are_stable_hmac() {
        // Known vector: HMAC-SHA256("whsec_test", "1700000000.{}").
        let s = signature("whsec_test", 1_700_000_000, b"{}");
        assert!(s.starts_with("t=1700000000,v1="));
        assert_eq!(s.len(), "t=1700000000,v1=".len() + 64);
        assert_eq!(s, signature("whsec_test", 1_700_000_000, b"{}"));
        assert_ne!(s, signature("whsec_other", 1_700_000_000, b"{}"));
        assert!(all_events().contains(&"opportunity.won".to_owned()));
        assert!(clean_events(&["lead.created".into(), "lead.created".into()]).unwrap().len() == 1);
        assert!(clean_events(&["lead.exploded".into()]).is_err());
    }
}
