//! Notifications: an in-app inbox per person, with optional email copies.
//!
//! Producers call [`push`] inside their own transaction; the row is created
//! by `app_notify`, which reads the recipient's private preferences. Email
//! copies are sent afterwards by the worker ([`spawn`]), so a slow mail
//! server never holds up a request and a rolled-back change sends nothing.

use std::time::Duration;

use axum::{
    Json,
    extract::{Path, Query},
    http::StatusCode,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::{
    AppState,
    auth::invalid,
    company::CompanyCtx,
    error::{AppError, AppResult},
    mail::OutgoingMail,
};

/// A kind of notification people can tune.
pub struct Kind {
    pub key: &'static str,
    /// Whether an email copy can be chosen (approval requests are already
    /// emailed by their workflow step).
    pub email: bool,
    /// Email copy when the person has not chosen.
    pub email_default: bool,
}

pub const KINDS: &[Kind] = &[
    Kind { key: "task.assigned", email: true, email_default: true },
    Kind { key: "approval.requested", email: false, email_default: false },
    Kind { key: "leave.decided", email: true, email_default: true },
    Kind { key: "document.expiring", email: true, email_default: true },
];

fn kind(key: &str) -> Option<&'static Kind> {
    KINDS.iter().find(|k| k.key == key)
}

/// Notify `user` (an active member of the current company). Nobody is
/// notified about their own actions (`actor`), except by automations.
pub async fn push(
    conn: &mut PgConnection,
    actor: Option<Uuid>,
    user: Uuid,
    key: &str,
    title: &str,
    body: Option<&str>,
    link: &str,
) -> AppResult<()> {
    if actor == Some(user) {
        return Ok(());
    }
    let k = kind(key).ok_or_else(|| AppError::Internal(anyhow::anyhow!("unknown notification kind {key}")))?;
    let title: String = title.replace(['\r', '\n'], " ").chars().take(200).collect();
    let body: Option<String> = body.map(|b| b.chars().take(1000).collect());
    sqlx::query("SELECT app_notify($1, $2, $3, $4, $5, $6)")
        .bind(user)
        .bind(key)
        .bind(title)
        .bind(body)
        .bind(link)
        .bind(k.email && k.email_default)
        .execute(conn)
        .await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Inbox
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct Notification {
    pub id: Uuid,
    pub kind: String,
    pub title: String,
    pub body: Option<String>,
    /// In-app path to open.
    pub link: Option<String>,
    pub actor_name: Option<String>,
    pub read_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Inbox {
    pub items: Vec<Notification>,
    pub unread: i64,
    /// Pass as `before` for older items; absent at the end.
    pub next: Option<DateTime<Utc>>,
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct InboxQuery {
    /// Only unread.
    pub unread: Option<bool>,
    /// Items created before this time.
    pub before: Option<DateTime<Utc>>,
    /// 1–100, default 30.
    pub limit: Option<i64>,
}

const SELECT: &str = "SELECT n.id, n.kind, n.title, n.body, n.link, u.full_name AS actor_name, n.read_at, n.created_at
   FROM notifications n LEFT JOIN users u ON u.id = n.actor_user_id";

async fn unread(ctx: &mut CompanyCtx) -> AppResult<i64> {
    Ok(sqlx::query_scalar("SELECT count(*) FROM notifications WHERE read_at IS NULL").fetch_one(ctx.tx.conn()).await?)
}

/// The caller's notifications, newest first.
#[utoipa::path(get, path = "/api/v1/notifications", tag = "notifications", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), InboxQuery),
    responses((status = 200, body = Inbox)))]
pub async fn list(mut ctx: CompanyCtx, Query(q): Query<InboxQuery>) -> AppResult<Json<Inbox>> {
    let limit = q.limit.unwrap_or(30).clamp(1, 100);
    // RLS limits rows to the caller; read-only (email-only) rows are skipped.
    let mut items: Vec<Notification> = sqlx::query_as(&format!(
        "{SELECT} WHERE NOT (n.read_at IS NOT NULL AND n.read_at = n.created_at)
            AND ($1::boolean IS NOT TRUE OR n.read_at IS NULL)
            AND ($2::timestamptz IS NULL OR n.created_at < $2)
          ORDER BY n.created_at DESC LIMIT $3"
    ))
    .bind(q.unread)
    .bind(q.before)
    .bind(limit + 1)
    .fetch_all(ctx.tx.conn())
    .await?;
    let next = if items.len() as i64 > limit {
        items.truncate(limit as usize);
        items.last().map(|n| n.created_at)
    } else {
        None
    };
    let unread = unread(&mut ctx).await?;
    ctx.commit().await?;
    Ok(Json(Inbox { items, unread, next }))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct UnreadCount {
    pub unread: i64,
}

/// How many unread notifications the caller has (for the bell).
#[utoipa::path(get, path = "/api/v1/notifications/unread", tag = "notifications", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 200, body = UnreadCount)))]
pub async fn unread_count(mut ctx: CompanyCtx) -> AppResult<Json<UnreadCount>> {
    let unread = unread(&mut ctx).await?;
    ctx.commit().await?;
    Ok(Json(UnreadCount { unread }))
}

/// Mark one notification read.
#[utoipa::path(post, path = "/api/v1/notifications/{id}/read", tag = "notifications", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    responses((status = 200, body = UnreadCount), (status = 404)))]
pub async fn mark_read(mut ctx: CompanyCtx, Path(id): Path<Uuid>) -> AppResult<Json<UnreadCount>> {
    let found = sqlx::query("UPDATE notifications SET read_at = coalesce(read_at, now()) WHERE id = $1")
        .bind(id)
        .execute(ctx.tx.conn())
        .await?;
    if found.rows_affected() == 0 {
        return Err(AppError::NotFound);
    }
    let unread = unread(&mut ctx).await?;
    ctx.commit().await?;
    Ok(Json(UnreadCount { unread }))
}

/// Mark every notification read.
#[utoipa::path(post, path = "/api/v1/notifications/read-all", tag = "notifications", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 200, body = UnreadCount)))]
pub async fn mark_all_read(mut ctx: CompanyCtx) -> AppResult<Json<UnreadCount>> {
    sqlx::query("UPDATE notifications SET read_at = now() WHERE read_at IS NULL").execute(ctx.tx.conn()).await?;
    ctx.commit().await?;
    Ok(Json(UnreadCount { unread: 0 }))
}

/// Remove one notification from the inbox.
#[utoipa::path(delete, path = "/api/v1/notifications/{id}", tag = "notifications", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    responses((status = 204), (status = 404)))]
pub async fn dismiss(mut ctx: CompanyCtx, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    let gone = sqlx::query("DELETE FROM notifications WHERE id = $1 AND email_status <> 'pending'")
        .bind(id)
        .execute(ctx.tx.conn())
        .await?;
    if gone.rows_affected() == 0 {
        return Err(AppError::NotFound);
    }
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------
// Preferences
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct Preference {
    pub kind: String,
    pub in_app: bool,
    pub email: bool,
    /// Whether an email copy can be chosen for this kind.
    #[serde(default)]
    pub email_available: bool,
}

async fn load_preferences(ctx: &mut CompanyCtx) -> AppResult<Vec<Preference>> {
    let rows: Vec<(String, bool, bool)> =
        sqlx::query_as("SELECT kind, in_app, email FROM notification_preferences").fetch_all(ctx.tx.conn()).await?;
    Ok(KINDS
        .iter()
        .map(|k| {
            let saved = rows.iter().find(|r| r.0 == k.key);
            Preference {
                kind: k.key.to_owned(),
                in_app: saved.map(|r| r.1).unwrap_or(true),
                email: k.email && saved.map(|r| r.2).unwrap_or(k.email_default),
                email_available: k.email,
            }
        })
        .collect())
}

/// The caller's choices for each kind of notification in this company.
#[utoipa::path(get, path = "/api/v1/notifications/preferences", tag = "notifications", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 200, body = Vec<Preference>)))]
pub async fn preferences(mut ctx: CompanyCtx) -> AppResult<Json<Vec<Preference>>> {
    let prefs = load_preferences(&mut ctx).await?;
    ctx.commit().await?;
    Ok(Json(prefs))
}

/// Save the caller's choices (any subset of kinds).
#[utoipa::path(put, path = "/api/v1/notifications/preferences", tag = "notifications", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")), request_body = Vec<Preference>,
    responses((status = 200, body = Vec<Preference>), (status = 422)))]
pub async fn save_preferences(
    mut ctx: CompanyCtx,
    Json(req): Json<Vec<Preference>>,
) -> AppResult<Json<Vec<Preference>>> {
    for p in &req {
        let k = kind(&p.kind).ok_or_else(|| invalid("kind", "unknown notification kind"))?;
        sqlx::query(
            "INSERT INTO notification_preferences (company_id, user_id, kind, in_app, email) VALUES ($1, $2, $3, $4, $5)
             ON CONFLICT (company_id, user_id, kind) DO UPDATE SET in_app = EXCLUDED.in_app, email = EXCLUDED.email",
        )
        .bind(ctx.company_id())
        .bind(ctx.user.user_id)
        .bind(k.key)
        .bind(p.in_app)
        .bind(k.email && p.email)
        .execute(ctx.tx.conn())
        .await?;
    }
    let prefs = load_preferences(&mut ctx).await?;
    ctx.commit().await?;
    Ok(Json(prefs))
}

// ---------------------------------------------------------------------------
// Worker
// ---------------------------------------------------------------------------

/// What one pass of the worker did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Pass {
    pub emails: usize,
    pub reminders: usize,
    pub objects_removed: usize,
    pub webhooks: usize,
    pub messages: usize,
}

type Claimed = (Uuid, Uuid, String, String, String, Option<String>, Option<String>);

/// Send pending email copies.
pub async fn deliver_emails(state: &AppState) -> anyhow::Result<usize> {
    let rows: Vec<Claimed> =
        sqlx::query_as("SELECT * FROM app_claim_notification_emails(50)").fetch_all(&state.pool).await?;
    let base = state.config.public_web_url.trim_end_matches('/');
    for (id, company, email, company_name, title, body, link) in &rows {
        let mut text = format!("{title}\n");
        if let Some(b) = body {
            text.push_str(&format!("{b}\n"));
        }
        if let Some(l) = link {
            text.push_str(&format!("\nOpen: {base}{l}\n"));
        }
        text.push_str(&format!("\n— {company_name}\nChoose which emails you get: {base}/notifications?settings=1\n"));
        let subject: String =
            format!("[{company_name}] {title}").replace(['\r', '\n'], " ").chars().take(200).collect();
        if let Err(e) = state.mailer.send(OutgoingMail { to: email.clone(), subject, body: text }).await {
            tracing::warn!(error = %e, "notification email");
            sqlx::query("SELECT app_mark_notification_email_failed($1, $2)")
                .bind(company)
                .bind(id)
                .execute(&state.pool)
                .await?;
        }
    }
    Ok(rows.len())
}

/// Daily-ish housekeeping: expiry reminders, old notifications, deleted files.
pub async fn housekeeping(state: &AppState) -> anyhow::Result<Pass> {
    let reminders: i32 = sqlx::query_scalar("SELECT app_queue_document_reminders()").fetch_one(&state.pool).await?;
    sqlx::query("SELECT app_prune_notifications()").execute(&state.pool).await?;
    sqlx::query("SELECT app_prune_webhook_deliveries()").execute(&state.pool).await?;
    // Next months' audit partitions exist before they are needed; old
    // entries go once past each company's retention.
    sqlx::query("SELECT app_ensure_audit_partitions(3)").execute(&state.pool).await?;
    sqlx::query("SELECT app_prune_audit_logs()").execute(&state.pool).await?;
    sqlx::query("SELECT app_prune_idempotency_keys()").execute(&state.pool).await?;
    sqlx::query("SELECT * FROM app_prune_operational_logs()").execute(&state.pool).await?;
    let keys: Vec<String> =
        sqlx::query_scalar("SELECT storage_key FROM app_claim_storage_trash(200)").fetch_all(&state.pool).await?;
    let mut removed = 0;
    for k in &keys {
        match state.storage.delete(k).await {
            Ok(()) => removed += 1,
            Err(e) => tracing::warn!(error = %e, "removing a deleted file from storage"),
        }
    }
    Ok(Pass { emails: 0, reminders: reminders as usize, objects_removed: removed, webhooks: 0, messages: 0 })
}

/// One full pass (tests and the worker).
pub async fn run_once(state: &AppState) -> anyhow::Result<Pass> {
    let mut pass = housekeeping(state).await?;
    pass.emails = deliver_emails(state).await?;
    pass.webhooks = crate::integrations::webhooks::deliver(state).await?;
    pass.messages = crate::integrations::messaging::deliver(state).await?;
    Ok(pass)
}

/// Outboxes (emails, webhooks, messages) every few seconds; housekeeping
/// every ten minutes.
pub fn spawn(state: AppState) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        tracing::info!("notification worker started");
        let mut last_housekeeping: Option<std::time::Instant> = None;
        loop {
            if last_housekeeping.is_none_or(|t| t.elapsed() >= Duration::from_secs(600)) {
                match housekeeping(&state).await {
                    Ok(p) if p.reminders > 0 || p.objects_removed > 0 => tracing::info!(?p, "housekeeping"),
                    Ok(_) => {}
                    Err(e) => tracing::warn!(error = %e, "notification housekeeping"),
                }
                last_housekeeping = Some(std::time::Instant::now());
            }
            // Outboxes: notification emails, webhook deliveries, SMS / WhatsApp.
            let (emails, hooks, messages) = tokio::join!(
                deliver_emails(&state),
                crate::integrations::webhooks::deliver(&state),
                crate::integrations::messaging::deliver(&state),
            );
            let mut busy = false;
            for (what, r) in [("notification emails", emails), ("webhooks", hooks), ("messages", messages)] {
                match r {
                    Ok(n) => busy |= n > 0,
                    Err(e) => tracing::warn!(error = %e, "{what}"),
                }
            }
            if !busy {
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
        }
    })
}
