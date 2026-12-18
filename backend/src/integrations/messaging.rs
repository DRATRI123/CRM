//! SMS and WhatsApp through the company's own provider accounts.
//!
//! One provider per channel: Twilio (SMS or WhatsApp) or Meta's WhatsApp
//! Cloud API. Tokens are stored encrypted and never returned. Messages to a
//! lead or customer are queued in `outbound_messages` and sent by the
//! worker ([`deliver`]); the record's timeline notes each one.

use std::time::Duration;

use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::{
    AppState,
    auth::invalid,
    authz::catalog::{
        CRM_CUSTOMERS_VIEW, CRM_LEADS_VIEW, INTEGRATIONS_MESSAGES_CREATE, INTEGRATIONS_PROVIDERS_CONFIGURE,
    },
    company::{CompanyCtx, clean_required},
    crm::{Parent, customer_attrs, lead_attrs, log_event},
    error::{AppError, AppResult},
    http::client::ClientMeta,
};

pub const CHANNELS: [&str; 2] = ["sms", "whatsapp"];

/// `+<country><number>`, 7–15 digits.
pub fn e164(raw: &str) -> Option<String> {
    let t = raw.trim();
    let rest = t.strip_prefix('+')?;
    if !rest.chars().all(|c| c.is_ascii_digit() || " -.()".contains(c)) {
        return None;
    }
    let digits: String = rest.chars().filter(char::is_ascii_digit).collect();
    (digits.len() >= 7 && digits.len() <= 15 && !digits.starts_with('0')).then(|| format!("+{digits}"))
}

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct Provider {
    pub id: Uuid,
    /// `sms` or `whatsapp`.
    pub channel: String,
    /// `twilio` or `meta_whatsapp`.
    pub provider: String,
    pub label: String,
    /// Non-secret settings (`account_sid`, `from`, `phone_number_id`).
    #[schema(value_type = Object)]
    pub settings: Value,
    pub is_active: bool,
    pub last_test_at: Option<DateTime<Utc>>,
    pub last_test_ok: Option<bool>,
    pub last_error: Option<String>,
    pub updated_at: DateTime<Utc>,
}

const SELECT: &str = "SELECT id, channel, provider, label, settings, is_active, last_test_at, last_test_ok, last_error,
        updated_at FROM messaging_providers";

fn guard(ctx: &CompanyCtx) -> AppResult<()> {
    ctx.require_signed_in()?;
    ctx.principal.require(&INTEGRATIONS_PROVIDERS_CONFIGURE)?;
    Ok(())
}

fn check_channel(channel: &str) -> AppResult<()> {
    if CHANNELS.contains(&channel) { Ok(()) } else { Err(AppError::NotFound) }
}

#[utoipa::path(get, path = "/api/v1/messaging/providers", tag = "integrations", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 200, body = [Provider]), (status = 403)))]
pub async fn providers(mut ctx: CompanyCtx) -> AppResult<Json<Vec<Provider>>> {
    guard(&ctx)?;
    let rows: Vec<Provider> = sqlx::query_as(&format!("{SELECT} ORDER BY channel")).fetch_all(ctx.tx.conn()).await?;
    ctx.commit().await?;
    Ok(Json(rows))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SaveProvider {
    /// `twilio` (SMS or WhatsApp) or `meta_whatsapp` (WhatsApp only).
    pub provider: String,
    pub label: String,
    /// Twilio: `account_sid` (AC…) and `from` (+number or a Messaging
    /// Service MG…). Meta: `phone_number_id`.
    #[schema(value_type = Object)]
    pub settings: Value,
    /// Twilio auth token or Meta access token. Required when connecting;
    /// omit to keep the saved one.
    #[serde(default)]
    pub secret: Option<String>,
    #[serde(default = "yes")]
    pub is_active: bool,
}

fn yes() -> bool {
    true
}

fn clean_settings(provider: &str, channel: &str, s: &Value) -> AppResult<Value> {
    let get = |k: &str| s.get(k).and_then(Value::as_str).map(str::trim).unwrap_or("");
    let hex32 = |v: &str, p: &str| v.len() == 34 && v.starts_with(p) && v[2..].chars().all(|c| c.is_ascii_hexdigit());
    match provider {
        "twilio" => {
            let sid = get("account_sid");
            if !hex32(sid, "AC") {
                return Err(invalid("settings.account_sid", "is the Account SID from the Twilio console (AC…)"));
            }
            let from = get("from");
            let from = if hex32(from, "MG") {
                from.to_owned()
            } else {
                e164(from).ok_or_else(|| {
                    invalid("settings.from", "is a sender number like +14155550123 or a Messaging Service SID (MG…)")
                })?
            };
            Ok(json!({ "account_sid": sid, "from": from }))
        }
        "meta_whatsapp" => {
            if channel != "whatsapp" {
                return Err(invalid("provider", "Meta's API sends WhatsApp messages only"));
            }
            let id = get("phone_number_id");
            if !(5..=30).contains(&id.len()) || !id.chars().all(|c| c.is_ascii_digit()) {
                return Err(invalid("settings.phone_number_id", "is the Phone number ID from WhatsApp Manager"));
            }
            Ok(json!({ "phone_number_id": id }))
        }
        _ => Err(invalid("provider", "must be twilio or meta_whatsapp")),
    }
}

/// Connect or update the provider for a channel.
#[utoipa::path(put, path = "/api/v1/messaging/providers/{channel}", tag = "integrations", security(("bearer" = [])),
    params(("channel" = String, Path), ("X-Company-Id" = Uuid, Header, description = "Active company")),
    request_body = SaveProvider, responses((status = 200, body = Provider), (status = 403), (status = 422)))]
pub async fn save_provider(
    State(state): State<AppState>,
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(channel): Path<String>,
    Json(req): Json<SaveProvider>,
) -> AppResult<Json<Provider>> {
    guard(&ctx)?;
    check_channel(&channel)?;
    let label = clean_required("label", &req.label, 80)?;
    let settings = clean_settings(&req.provider, &channel, &req.settings)?;
    let secret = req.secret.as_deref().map(str::trim).filter(|s| !s.is_empty());
    if let Some(s) = secret
        && (s.len() < 16 || s.len() > 1000 || s.chars().any(char::is_whitespace))
    {
        return Err(invalid("secret", "does not look like a provider token"));
    }
    let existing: Option<(Uuid, String)> =
        sqlx::query_as("SELECT id, provider FROM messaging_providers WHERE channel = $1")
            .bind(&channel)
            .fetch_optional(ctx.tx.conn())
            .await?;
    let id = match existing {
        Some((id, old_provider)) => {
            // Switching provider needs that provider's token.
            if secret.is_none() && old_provider != req.provider {
                return Err(invalid("secret", "enter the token for the new provider"));
            }
            sqlx::query(
                "UPDATE messaging_providers SET provider = $2, label = $3, settings = $4, is_active = $5,
                        secret_enc = coalesce($6, secret_enc), key_id = CASE WHEN $6 IS NULL THEN key_id ELSE $7 END,
                        updated_at = now(),
                        last_test_at = NULL, last_test_ok = NULL, last_error = NULL
                  WHERE id = $1",
            )
            .bind(id)
            .bind(&req.provider)
            .bind(&label)
            .bind(&settings)
            .bind(req.is_active)
            .bind(secret.map(|s| state.config.auth.seal(s.as_bytes())))
            .bind(&state.config.auth.data_key_id)
            .execute(ctx.tx.conn())
            .await?;
            id
        }
        None => {
            let s = secret.ok_or_else(|| invalid("secret", "is required to connect the provider"))?;
            sqlx::query_scalar(
                "INSERT INTO messaging_providers (company_id, channel, provider, label, settings, secret_enc, is_active, created_by,
                                                  key_id)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) RETURNING id",
            )
            .bind(ctx.company_id())
            .bind(&channel)
            .bind(&req.provider)
            .bind(&label)
            .bind(&settings)
            .bind(state.config.auth.seal(s.as_bytes()))
            .bind(req.is_active)
            .bind(ctx.user.user_id)
            .bind(&state.config.auth.data_key_id)
            .fetch_one(ctx.tx.conn())
            .await?
        }
    };
    ctx.audit(
        &meta,
        "integrations.provider.saved",
        "messaging_provider",
        id,
        json!({ "channel": channel, "provider": req.provider, "settings": settings, "token_changed": secret.is_some(),
                "is_active": req.is_active }),
    )
    .await?;
    let p: Provider = sqlx::query_as(&format!("{SELECT} WHERE id = $1")).bind(id).fetch_one(ctx.tx.conn()).await?;
    ctx.commit().await?;
    Ok(Json(p))
}

/// Disconnect a channel's provider; messages still waiting fail, the log stays.
#[utoipa::path(delete, path = "/api/v1/messaging/providers/{channel}", tag = "integrations", security(("bearer" = [])),
    params(("channel" = String, Path), ("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 204), (status = 403), (status = 404)))]
pub async fn delete_provider(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(channel): Path<String>,
) -> AppResult<StatusCode> {
    guard(&ctx)?;
    check_channel(&channel)?;
    sqlx::query(
        "UPDATE outbound_messages SET status = 'failed', error = 'The provider was disconnected before sending'
          WHERE status IN ('queued', 'sending')
            AND provider_id = (SELECT id FROM messaging_providers WHERE channel = $1)",
    )
    .bind(&channel)
    .execute(ctx.tx.conn())
    .await?;
    let id: Uuid = sqlx::query_scalar("DELETE FROM messaging_providers WHERE channel = $1 RETURNING id")
        .bind(&channel)
        .fetch_optional(ctx.tx.conn())
        .await?
        .ok_or(AppError::NotFound)?;
    ctx.audit(&meta, "integrations.provider.removed", "messaging_provider", id, json!({ "channel": channel })).await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct TestMessage {
    /// Your own number, `+<country><number>`.
    pub to: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TestResult {
    pub ok: bool,
    /// Provider's message id when accepted.
    pub provider_message_id: Option<String>,
    pub error: Option<String>,
}

/// Send a test message now and record the result on the provider.
#[utoipa::path(post, path = "/api/v1/messaging/providers/{channel}/test", tag = "integrations", security(("bearer" = [])),
    params(("channel" = String, Path), ("X-Company-Id" = Uuid, Header, description = "Active company")),
    request_body = TestMessage, responses((status = 200, body = TestResult), (status = 403), (status = 404), (status = 422)))]
pub async fn test_provider(
    State(state): State<AppState>,
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(channel): Path<String>,
    Json(req): Json<TestMessage>,
) -> AppResult<Json<TestResult>> {
    guard(&ctx)?;
    check_channel(&channel)?;
    let to = e164(&req.to).ok_or_else(|| invalid("to", "use the international format, e.g. +919876543210"))?;
    state.limiter.hit(&format!("msgtest:{}", ctx.company_id()), 10, Duration::from_secs(600)).await?;
    let (id, provider, settings, secret_enc): (Uuid, String, Value, Vec<u8>) =
        sqlx::query_as("SELECT id, provider, settings, secret_enc FROM messaging_providers WHERE channel = $1")
            .bind(&channel)
            .fetch_optional(ctx.tx.conn())
            .await?
            .ok_or(AppError::NotFound)?;
    let company: String = sqlx::query_scalar("SELECT name FROM companies WHERE id = $1")
        .bind(ctx.company_id())
        .fetch_one(ctx.tx.conn())
        .await?;
    let body = format!("Test message from {company} — your {channel} connection works.");
    let outcome = send(&state, &provider, &channel, &settings, &secret_enc, &to, &body).await;
    let (ok, mid, err) = match outcome {
        Ok(mid) => (true, Some(mid), None),
        Err(e) => (false, None, Some(e.message)),
    };
    sqlx::query(
        "UPDATE messaging_providers SET last_test_at = now(), last_test_ok = $2, last_error = $3 WHERE id = $1",
    )
    .bind(id)
    .bind(ok)
    .bind(&err)
    .execute(ctx.tx.conn())
    .await?;
    ctx.audit(&meta, "integrations.provider.tested", "messaging_provider", id, json!({ "channel": channel, "ok": ok }))
        .await?;
    ctx.commit().await?;
    Ok(Json(TestResult { ok, provider_message_id: mid, error: err }))
}

// ---------------------------------------------------------------------------
// Messages on records
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct Message {
    pub id: Uuid,
    pub channel: String,
    pub to_number: String,
    pub body: String,
    /// `queued`, `sending`, `sent` or `failed`.
    pub status: String,
    pub error: Option<String>,
    pub sent_by: Option<Uuid>,
    pub sent_by_name: Option<String>,
    pub created_at: DateTime<Utc>,
    pub sent_at: Option<DateTime<Utc>>,
}

const MSG_SELECT: &str = "SELECT m.id, m.channel, m.to_number, m.body, m.status, m.error, m.sent_by,
        coalesce(u.display_name, u.full_name) AS sent_by_name, m.created_at, m.sent_at
   FROM outbound_messages m LEFT JOIN users u ON u.id = m.sent_by";

#[derive(Debug, Deserialize, IntoParams)]
pub struct RecordQuery {
    /// `lead` or `customer`.
    pub record_type: String,
    pub record_id: Uuid,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Thread {
    pub items: Vec<Message>,
    /// Channels with an active provider.
    pub channels: Vec<String>,
    pub can_send: bool,
    /// The record's phone in international format, when it has one.
    pub suggested_to: Option<String>,
}

/// Check the record is visible; returns its attributes and phone.
async fn record(
    ctx: &mut CompanyCtx,
    record_type: &str,
    id: Uuid,
) -> AppResult<(crate::authz::RecordAttrs, Option<String>)> {
    let (attrs, perm, sql) = match record_type {
        "lead" => (lead_attrs(ctx, id).await?, &CRM_LEADS_VIEW, "SELECT phone FROM leads WHERE id = $1"),
        "customer" => {
            (customer_attrs(ctx, id).await?, &CRM_CUSTOMERS_VIEW, "SELECT phone FROM customers WHERE id = $1")
        }
        _ => return Err(invalid("record_type", "must be lead or customer")),
    };
    if !ctx.principal.decide(perm).permits(&ctx.principal, &attrs) {
        return Err(AppError::NotFound);
    }
    let phone: Option<String> = sqlx::query_scalar(sql).bind(id).fetch_one(ctx.tx.conn()).await?;
    Ok((attrs, phone))
}

async fn active_channels(ctx: &mut CompanyCtx) -> AppResult<Vec<String>> {
    Ok(sqlx::query_scalar("SELECT channel FROM messaging_providers WHERE is_active ORDER BY channel")
        .fetch_all(ctx.tx.conn())
        .await?)
}

#[utoipa::path(get, path = "/api/v1/messages", tag = "integrations", security(("bearer" = [])),
    params(RecordQuery, ("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 200, body = Thread), (status = 403), (status = 404)))]
pub async fn list(mut ctx: CompanyCtx, Query(q): Query<RecordQuery>) -> AppResult<Json<Thread>> {
    let (attrs, phone) = record(&mut ctx, &q.record_type, q.record_id).await?;
    let can_send = ctx.principal.decide(&INTEGRATIONS_MESSAGES_CREATE).permits(&ctx.principal, &attrs);
    let items: Vec<Message> = sqlx::query_as(&format!(
        "{MSG_SELECT} WHERE m.record_type = $1 AND m.record_id = $2 ORDER BY m.created_at DESC LIMIT 100"
    ))
    .bind(&q.record_type)
    .bind(q.record_id)
    .fetch_all(ctx.tx.conn())
    .await?;
    let channels = active_channels(&mut ctx).await?;
    ctx.commit().await?;
    Ok(Json(Thread { items, channels, can_send, suggested_to: phone.as_deref().and_then(e164) }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SendMessage {
    pub record_type: String,
    pub record_id: Uuid,
    /// `sms` or `whatsapp`.
    pub channel: String,
    /// `+<country><number>`; usually the record's own phone.
    pub to: String,
    pub body: String,
}

#[utoipa::path(post, path = "/api/v1/messages", tag = "integrations", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")), request_body = SendMessage,
    responses((status = 202, body = Message), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn send_message(
    State(state): State<AppState>,
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Json(req): Json<SendMessage>,
) -> AppResult<(StatusCode, Json<Message>)> {
    let (attrs, _) = record(&mut ctx, &req.record_type, req.record_id).await?;
    ctx.principal.require_for(&INTEGRATIONS_MESSAGES_CREATE, &attrs)?;
    if !CHANNELS.contains(&req.channel.as_str()) {
        return Err(invalid("channel", "must be sms or whatsapp"));
    }
    let to = e164(&req.to).ok_or_else(|| invalid("to", "use the international format, e.g. +919876543210"))?;
    let body = req.body.trim();
    if body.is_empty() || body.chars().count() > 1600 {
        return Err(invalid("body", "write 1–1600 characters"));
    }
    state.limiter.hit(&format!("msg:{}", ctx.user.user_id), 60, Duration::from_secs(3600)).await?;
    let provider: Uuid = sqlx::query_scalar("SELECT id FROM messaging_providers WHERE channel = $1 AND is_active")
        .bind(&req.channel)
        .fetch_optional(ctx.tx.conn())
        .await?
        .ok_or_else(|| AppError::Conflict(format!("no {} provider is connected; ask an admin", req.channel)))?;
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO outbound_messages (company_id, provider_id, channel, record_type, record_id, to_number, body, sent_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8) RETURNING id",
    )
    .bind(ctx.company_id())
    .bind(provider)
    .bind(&req.channel)
    .bind(&req.record_type)
    .bind(req.record_id)
    .bind(&to)
    .bind(body)
    .bind(ctx.user.user_id)
    .fetch_one(ctx.tx.conn())
    .await?;
    let parent = if req.record_type == "lead" { Parent::Lead(req.record_id) } else { Parent::Customer(req.record_id) };
    let preview: String = body.chars().take(280).collect();
    log_event(
        &mut ctx,
        parent,
        "message_sent",
        &preview,
        json!({ "message_id": id, "channel": req.channel, "to": to }),
    )
    .await?;
    ctx.audit(
        &meta,
        "integrations.message.queued",
        &req.record_type,
        req.record_id,
        json!({ "message_id": id, "channel": req.channel, "to": to }),
    )
    .await?;
    let m: Message = sqlx::query_as(&format!("{MSG_SELECT} WHERE m.id = $1")).bind(id).fetch_one(ctx.tx.conn()).await?;
    ctx.commit().await?;
    Ok((StatusCode::ACCEPTED, Json(m)))
}

// ---------------------------------------------------------------------------
// Provider calls
// ---------------------------------------------------------------------------

#[derive(Debug)]
pub struct SendError {
    pub message: String,
    /// Worth trying again (rate limits, outages).
    pub retry: bool,
}

fn form_encode(pairs: &[(&str, &str)]) -> String {
    fn enc(s: &str) -> String {
        s.bytes()
            .map(|b| match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
                b' ' => "+".into(),
                _ => format!("%{b:02X}"),
            })
            .collect()
    }
    pairs.iter().map(|(k, v)| format!("{}={}", enc(k), enc(v))).collect::<Vec<_>>().join("&")
}

/// Send one message through a provider; returns the provider's message id.
pub async fn send(
    state: &AppState,
    provider: &str,
    channel: &str,
    settings: &Value,
    secret_enc: &[u8],
    to: &str,
    body: &str,
) -> Result<String, SendError> {
    let fail = |m: &str, retry: bool| SendError { message: m.to_owned(), retry };
    let secret = state
        .config
        .auth
        .open(None, secret_enc)
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
        .ok_or_else(|| fail("the saved token could not be read; enter it again", false))?;
    let get = |k: &str| settings.get(k).and_then(Value::as_str).unwrap_or("").to_owned();
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| fail("could not prepare the request", true))?;
    let res = match provider {
        "twilio" => {
            let sid = get("account_sid");
            let from = get("from");
            let wa = |n: &str| if channel == "whatsapp" { format!("whatsapp:{n}") } else { n.to_owned() };
            let to_s = wa(to);
            let from_s = wa(&from);
            let mut pairs = vec![("To", to_s.as_str()), ("Body", body)];
            if from.starts_with("MG") {
                pairs.push(("MessagingServiceSid", from.as_str()));
            } else {
                pairs.push(("From", from_s.as_str()));
            }
            client
                .post(format!("{}/2010-04-01/Accounts/{sid}/Messages.json", state.config.twilio_api_base))
                .basic_auth(&sid, Some(&secret))
                .header("content-type", "application/x-www-form-urlencoded")
                .body(form_encode(&pairs))
                .send()
                .await
        }
        "meta_whatsapp" => {
            client
                .post(format!("{}/{}/messages", state.config.whatsapp_api_base, get("phone_number_id")))
                .bearer_auth(&secret)
                .json(&json!({
                    "messaging_product": "whatsapp",
                    "to": to.trim_start_matches('+'),
                    "type": "text",
                    "text": { "preview_url": false, "body": body },
                }))
                .send()
                .await
        }
        _ => return Err(fail("unknown provider", false)),
    }
    .map_err(|e| {
        if e.is_timeout() {
            fail("the provider did not answer in time", true)
        } else {
            fail("could not reach the provider", true)
        }
    })?;
    let status = res.status();
    let json: Value = res.json().await.unwrap_or(Value::Null);
    if status.is_success() {
        let id = match provider {
            "twilio" => json.get("sid").and_then(Value::as_str),
            _ => json.pointer("/messages/0/id").and_then(Value::as_str),
        };
        return Ok(id.unwrap_or("").chars().take(120).collect());
    }
    let reason = json
        .get("message")
        .or_else(|| json.pointer("/error/message"))
        .and_then(Value::as_str)
        .map(|m| m.chars().take(300).collect::<String>())
        .unwrap_or_else(|| format!("the provider answered {}", status.as_u16()));
    let retry = status.as_u16() == 429 || status.is_server_error();
    let message = if status.as_u16() == 401 || status.as_u16() == 403 {
        format!("the provider refused the credentials: {reason}")
    } else {
        reason
    };
    Err(SendError { message, retry })
}

type Claimed = (Uuid, Uuid, String, String, String, i32, String, Value, Vec<u8>);

/// Worker: send due messages. Returns how many were attempted.
pub async fn deliver(state: &AppState) -> anyhow::Result<usize> {
    let rows: Vec<Claimed> =
        sqlx::query_as("SELECT * FROM app_claim_outbound_messages(20)").fetch_all(&state.pool).await?;
    let n = rows.len();
    let mut tasks = tokio::task::JoinSet::new();
    for (id, company, channel, to, body, _attempts, provider, settings, secret_enc) in rows {
        let state = state.clone();
        tasks.spawn(async move {
            let outcome = send(&state, &provider, &channel, &settings, &secret_enc, &to, &body).await;
            let (ok, retry, mid, err) = match outcome {
                Ok(mid) => (true, false, Some(mid), None),
                Err(e) => (false, e.retry, None, Some(e.message)),
            };
            if let Err(e) = sqlx::query("SELECT app_finish_outbound_message($1, $2, $3, $4, $5, $6)")
                .bind(company)
                .bind(id)
                .bind(ok)
                .bind(retry)
                .bind(mid)
                .bind(err)
                .execute(&state.pool)
                .await
            {
                tracing::warn!(error = %e, "recording a sent message");
            }
        });
    }
    while tasks.join_next().await.is_some() {}
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_forms() {
        assert_eq!(e164("+91 98765-43210").as_deref(), Some("+919876543210"));
        assert_eq!(e164("98765 43210"), None);
        assert_eq!(e164("+0123456789"), None);
        assert_eq!(e164("+12"), None);
        assert_eq!(
            form_encode(&[("To", "whatsapp:+91"), ("Body", "Namaste ૐ & bye")]),
            "To=whatsapp%3A%2B91&Body=Namaste+%E0%AB%90+%26+bye"
        );
        assert!(clean_settings("meta_whatsapp", "sms", &json!({ "phone_number_id": "123456" })).is_err());
        assert!(
            clean_settings(
                "twilio",
                "sms",
                &json!({ "account_sid": format!("AC{}", "a".repeat(32)), "from": "+14155550123" })
            )
            .is_ok()
        );
    }
}
