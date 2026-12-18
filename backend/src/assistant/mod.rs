//! AI assistant.
//!
//! Two halves:
//!
//! * **Conversations** (`/api/v1/assistant/*`): private to the person asking
//!   (RLS checks company *and* user). Sending a message stores it, mints a
//!   five-minute delegation token for this user, session and company, and asks
//!   the intelligence service for an answer.
//! * **Delegated reads** (`/internal/v1/delegated/*`): how the intelligence
//!   service looks things up. A request must carry a valid service signature
//!   *and* a delegation token; it is then sent through the ordinary public
//!   handlers as that user, so every permission and scope check applies
//!   unchanged. Only an allow-list of read endpoints is reachable, nothing
//!   that writes, exports or touches pay, sessions or credentials.

use std::time::Duration;

use axum::{
    Json, Router,
    body::Body,
    extract::{Path, Query, Request, State},
    http::{HeaderValue, Method, StatusCode},
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tower::ServiceExt;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::{
    AppState,
    analytics::forecast::call_with_timeout,
    auth::{AuthUser, invalid, jwt, session_active},
    authz::catalog::AI_ASSISTANT_VIEW,
    company::{COMPANY_HEADER, CompanyCtx, clean_optional, clean_required},
    db::{TenantContext, TenantTx},
    error::{AppError, AppResult},
    http::client::ClientMeta,
    internal_auth,
};

pub const DELEGATED_PREFIX: &str = "/internal/v1/delegated/";
pub const DELEGATION_HEADER: &str = "x-delegation-token";
/// How long the intelligence service may act for the user.
pub const DELEGATION_TTL_SECS: i64 = 300;
/// Upper bound for one answer, tool calls included.
pub const ANSWER_TIMEOUT: Duration = Duration::from_secs(150);
const MAX_QUESTION_CHARS: usize = 4000;
/// Earlier turns sent with a question (the newest ones).
const HISTORY_TURNS: i64 = 20;

// ---------------------------------------------------------------------------
// Delegated, read-only access for the intelligence service
// ---------------------------------------------------------------------------

/// GET endpoints the assistant may read (a path or a path prefix).
const READ_PATHS: &[&str] = &[
    "company",
    "branches",
    "departments",
    "members",
    "holidays",
    "leave-types",
    "leave/balances",
    "leave-requests",
    "attendance/summary",
    "lead-sources",
    "leads",
    "customers",
    "segments",
    "crm/summary",
    "crm/tags",
    "crm/timeline",
    "sales/summary",
    "pipelines",
    "opportunities",
    "quotations",
    "sales-orders",
    "sales-targets",
    "work/summary",
    "projects",
    "tasks",
    "time-entries",
    "approvals",
    "analytics/catalog",
    "dashboards",
];

/// POST endpoints that only read.
const READ_POSTS: &[&str] = &["analytics/query", "analytics/drill", "analytics/forecast"];

/// Whether the assistant may make this request at all (permissions are
/// checked afterwards by the handler, as for the user).
pub fn delegable(method: &Method, rest: &str) -> bool {
    if rest.is_empty()
        || rest.contains("..")
        || rest.contains("//")
        || rest.contains('%')
        || rest.contains('\\')
        || rest.starts_with('/')
    {
        return false;
    }
    if *method == Method::GET {
        // `me` alone: not `me/sessions` or `me/login-history`.
        rest == "me"
            || READ_PATHS.iter().any(|p| rest == *p || rest.strip_prefix(p).is_some_and(|r| r.starts_with('/')))
    } else if *method == Method::POST {
        READ_POSTS.contains(&rest)
    } else {
        false
    }
}

/// `/internal/v1/delegated/{*rest}`: verify, then replay as the user.
pub async fn delegated(state: AppState, api: Router, req: Request) -> Response {
    match prepare(&state, req).await {
        Ok(req) => match api.oneshot(req).await {
            Ok(res) => res,
            Err(never) => match never {},
        },
        Err(e) => e.into_response(),
    }
}

async fn prepare(state: &AppState, req: Request) -> AppResult<Request> {
    // Without a configured service secret this route does not exist.
    let cfg = state.config.intelligence.as_ref().ok_or(AppError::NotFound)?;
    let (parts, body) = req.into_parts();
    let bytes = axum::body::to_bytes(body, 256 * 1024)
        .await
        .map_err(|_| AppError::BadRequest("request body too large".into()))?;
    let path_and_query = parts.uri.path_and_query().map(|p| p.as_str()).unwrap_or_default();
    let header = |name: &str| parts.headers.get(name).and_then(|v| v.to_str().ok()).unwrap_or_default();
    let unauthorized = || AppError::Unauthorized("invalid delegated request".into());

    if !internal_auth::verify(
        &cfg.secret,
        header(internal_auth::TIMESTAMP_HEADER),
        header(internal_auth::SIGNATURE_HEADER),
        parts.method.as_str(),
        path_and_query,
        &bytes,
    ) {
        return Err(unauthorized());
    }
    let claims = jwt::verify(&state.config.auth.jwt_secret, header(DELEGATION_HEADER), jwt::TokenKind::Delegation)
        .ok_or_else(unauthorized)?;
    let (Some(sid), Some(company)) = (claims.sid, claims.cid) else { return Err(unauthorized()) };
    // Signing out ends the assistant's access at once.
    if !session_active(&state.pool, claims.sub, sid).await? {
        return Err(AppError::Unauthorized("session has ended".into()));
    }

    let rest = parts.uri.path().strip_prefix(DELEGATED_PREFIX).unwrap_or_default();
    if !delegable(&parts.method, rest) {
        return Err(AppError::Forbidden("this is not available to the assistant".into()));
    }
    let uri = match parts.uri.query() {
        Some(q) => format!("/api/v1/{rest}?{q}"),
        None => format!("/api/v1/{rest}"),
    };
    let mut builder = Request::builder().method(parts.method.clone()).uri(uri);
    // Only these headers pass; the company always comes from the token.
    for name in ["content-type", "x-request-id", "accept-language"] {
        if let Some(v) = parts.headers.get(name) {
            builder = builder.header(name, v.clone());
        }
    }
    builder = builder.header(COMPANY_HEADER, HeaderValue::from_str(&company.to_string()).expect("uuid header"));
    let mut out = builder.body(Body::from(bytes)).map_err(|e| AppError::Internal(e.into()))?;
    out.extensions_mut().insert(AuthUser { user_id: claims.sub, session_id: sid });
    if let Some(ci) = parts.extensions.get::<axum::extract::ConnectInfo<std::net::SocketAddr>>() {
        out.extensions_mut().insert(*ci);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Conversations
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize, ToSchema)]
pub struct Conversation {
    pub id: Uuid,
    pub title: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Message {
    pub id: Uuid,
    /// `user` or `assistant`.
    pub role: String,
    /// The question, or the answer in Markdown.
    pub content: String,
    /// Charts the answer was built from: `[{kind, title, spec, result}]`.
    #[schema(value_type = Vec<Object>)]
    pub artifacts: Value,
    /// Read-only lookups the assistant made: `[{name, ok}]`.
    #[schema(value_type = Vec<Object>)]
    pub tools: Value,
    /// `complete`, `refused`, `truncated` or `failed`.
    pub outcome: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ConversationDetail {
    #[serde(flatten)]
    pub conversation: Conversation,
    pub messages: Vec<Message>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Status {
    /// Whether answers can be produced right now (the service and a model are configured).
    pub available: bool,
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct ListQuery {
    /// Title contains this text.
    pub q: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct AskRequest {
    /// Omit to start a new conversation.
    pub conversation_id: Option<Uuid>,
    /// The question (1–4000 characters).
    pub text: String,
    /// Language to answer in: `en`, `gu` or `hi` (default `en`).
    pub locale: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AskResponse {
    pub conversation: Conversation,
    pub question: Message,
    pub answer: Message,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct RenameRequest {
    pub title: String,
}

fn conversation(row: (Uuid, String, DateTime<Utc>, DateTime<Utc>)) -> Conversation {
    Conversation { id: row.0, title: row.1, created_at: row.2, updated_at: row.3 }
}

type MessageRow = (Uuid, String, String, Value, Value, String, DateTime<Utc>);

fn message(r: MessageRow) -> Message {
    Message { id: r.0, role: r.1, content: r.2, artifacts: r.3, tools: r.4, outcome: r.5, created_at: r.6 }
}

async fn load(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<Conversation> {
    // RLS already limits rows to the caller; the user_id test is belt and braces.
    let row: Option<(Uuid, String, DateTime<Utc>, DateTime<Utc>)> = sqlx::query_as(
        "SELECT id, title, created_at, updated_at FROM assistant_conversations
          WHERE id = $1 AND user_id = $2 AND deleted_at IS NULL",
    )
    .bind(id)
    .bind(ctx.user.user_id)
    .fetch_optional(ctx.tx.conn())
    .await?;
    row.map(conversation).ok_or(AppError::NotFound)
}

#[utoipa::path(get, path = "/api/v1/assistant/status", tag = "assistant",
    responses((status = 200, body = Status)))]
pub async fn status(State(state): State<AppState>, ctx: CompanyCtx) -> AppResult<Json<Status>> {
    ctx.require_signed_in()?;
    ctx.principal.require(&AI_ASSISTANT_VIEW)?;
    let available = match state.config.intelligence {
        None => false,
        Some(_) => call_with_timeout(&state, "/internal/v1/assistant/status", &json!({}), Duration::from_secs(5))
            .await
            .ok()
            .and_then(|v| v["available"].as_bool())
            .unwrap_or(false),
    };
    ctx.commit().await?;
    Ok(Json(Status { available }))
}

#[utoipa::path(get, path = "/api/v1/assistant/conversations", tag = "assistant", params(ListQuery),
    responses((status = 200, body = Vec<Conversation>)))]
pub async fn list(mut ctx: CompanyCtx, Query(q): Query<ListQuery>) -> AppResult<Json<Vec<Conversation>>> {
    ctx.require_signed_in()?;
    ctx.principal.require(&AI_ASSISTANT_VIEW)?;
    let search = q.q.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
    let rows: Vec<(Uuid, String, DateTime<Utc>, DateTime<Utc>)> = sqlx::query_as(
        "SELECT id, title, created_at, updated_at FROM assistant_conversations
          WHERE user_id = $1 AND deleted_at IS NULL
            AND ($2::text IS NULL OR title ILIKE '%' || $2 || '%')
          ORDER BY updated_at DESC LIMIT 100",
    )
    .bind(ctx.user.user_id)
    .bind(search)
    .fetch_all(ctx.tx.conn())
    .await?;
    ctx.commit().await?;
    Ok(Json(rows.into_iter().map(conversation).collect()))
}

#[utoipa::path(get, path = "/api/v1/assistant/conversations/{id}", tag = "assistant",
    responses((status = 200, body = ConversationDetail), (status = 404)))]
pub async fn get(mut ctx: CompanyCtx, Path(id): Path<Uuid>) -> AppResult<Json<ConversationDetail>> {
    ctx.require_signed_in()?;
    ctx.principal.require(&AI_ASSISTANT_VIEW)?;
    let conversation = load(&mut ctx, id).await?;
    let rows: Vec<MessageRow> = sqlx::query_as(
        "SELECT id, role, content, artifacts, tools, outcome, created_at FROM assistant_messages
          WHERE conversation_id = $1 ORDER BY created_at, id",
    )
    .bind(id)
    .fetch_all(ctx.tx.conn())
    .await?;
    ctx.commit().await?;
    Ok(Json(ConversationDetail { conversation, messages: rows.into_iter().map(message).collect() }))
}

#[utoipa::path(patch, path = "/api/v1/assistant/conversations/{id}", tag = "assistant", request_body = RenameRequest,
    responses((status = 200, body = Conversation), (status = 404)))]
pub async fn rename(
    mut ctx: CompanyCtx,
    Path(id): Path<Uuid>,
    Json(req): Json<RenameRequest>,
) -> AppResult<Json<Conversation>> {
    ctx.require_signed_in()?;
    ctx.principal.require(&AI_ASSISTANT_VIEW)?;
    let title = clean_required("title", &req.title, 120)?;
    load(&mut ctx, id).await?;
    let row: (Uuid, String, DateTime<Utc>, DateTime<Utc>) = sqlx::query_as(
        "UPDATE assistant_conversations SET title = $2, updated_at = now() WHERE id = $1
         RETURNING id, title, created_at, updated_at",
    )
    .bind(id)
    .bind(title)
    .fetch_one(ctx.tx.conn())
    .await?;
    ctx.commit().await?;
    Ok(Json(conversation(row)))
}

#[utoipa::path(delete, path = "/api/v1/assistant/conversations/{id}", tag = "assistant",
    responses((status = 204), (status = 404)))]
pub async fn delete(mut ctx: CompanyCtx, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    ctx.require_signed_in()?;
    ctx.principal.require(&AI_ASSISTANT_VIEW)?;
    load(&mut ctx, id).await?;
    // Questions can be sensitive: remove the messages outright.
    sqlx::query("DELETE FROM assistant_messages WHERE conversation_id = $1").bind(id).execute(ctx.tx.conn()).await?;
    sqlx::query("UPDATE assistant_conversations SET deleted_at = now(), title = 'Deleted' WHERE id = $1")
        .bind(id)
        .execute(ctx.tx.conn())
        .await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// A title from the first question: its first line, at most 60 characters.
fn title_from(text: &str) -> String {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("New conversation");
    let mut t: String = line.chars().take(60).collect();
    if line.chars().count() > 60 {
        t = format!("{}…", t.trim_end());
    }
    t
}

/// The service's answer, as far as the core needs to understand it.
#[derive(Debug, Deserialize)]
struct Answer {
    reply: String,
    #[serde(default)]
    artifacts: Vec<Value>,
    #[serde(default)]
    tools: Vec<Value>,
    #[serde(default = "complete")]
    outcome: String,
    #[serde(default)]
    usage: Usage,
}

#[derive(Debug, Default, Deserialize)]
struct Usage {
    #[serde(default)]
    input_tokens: i64,
    #[serde(default)]
    output_tokens: i64,
}

fn complete() -> String {
    "complete".into()
}

#[utoipa::path(post, path = "/api/v1/assistant/messages", tag = "assistant", request_body = AskRequest,
    responses((status = 200, body = AskResponse), (status = 422), (status = 429), (status = 503)))]
pub async fn ask(
    State(state): State<AppState>,
    meta: ClientMeta,
    mut ctx: CompanyCtx,
    Json(req): Json<AskRequest>,
) -> AppResult<Json<AskResponse>> {
    ctx.require_signed_in()?;
    ctx.principal.require(&AI_ASSISTANT_VIEW)?;
    let text = clean_required("text", &req.text, MAX_QUESTION_CHARS)?;
    let locale = match clean_optional("locale", req.locale.as_deref().unwrap_or(""), 5)?.as_deref() {
        None | Some("en") => "en",
        Some("gu") => "gu",
        Some("hi") => "hi",
        Some(_) => return Err(invalid("locale", "must be en, gu or hi")),
    };
    if state.config.intelligence.is_none() {
        return Err(AppError::Unavailable("the assistant is not set up on this server".into()));
    }
    let (user, company) = (ctx.user, ctx.company_id());
    state.limiter.hit(&format!("assistant:user:{}", user.user_id), 30, Duration::from_secs(3600)).await?;

    let conv = match req.conversation_id {
        Some(id) => load(&mut ctx, id).await?,
        None => {
            let row: (Uuid, String, DateTime<Utc>, DateTime<Utc>) = sqlx::query_as(
                "INSERT INTO assistant_conversations (company_id, id, user_id, title)
                 VALUES ($1, $2, $3, $4) RETURNING id, title, created_at, updated_at",
            )
            .bind(company)
            .bind(Uuid::now_v7())
            .bind(user.user_id)
            .bind(title_from(&text))
            .fetch_one(ctx.tx.conn())
            .await?;
            conversation(row)
        }
    };
    // Earlier turns, oldest first.
    let mut history: Vec<(String, String)> = sqlx::query_as(
        "SELECT role, content FROM assistant_messages WHERE conversation_id = $1
          ORDER BY created_at DESC, id DESC LIMIT $2",
    )
    .bind(conv.id)
    .bind(HISTORY_TURNS * 2)
    .fetch_all(ctx.tx.conn())
    .await?;
    history.reverse();
    let question: MessageRow = sqlx::query_as(
        "INSERT INTO assistant_messages (company_id, id, conversation_id, role, content)
         VALUES ($1, $2, $3, 'user', $4)
         RETURNING id, role, content, artifacts, tools, outcome, created_at",
    )
    .bind(company)
    .bind(Uuid::now_v7())
    .bind(conv.id)
    .bind(&text)
    .fetch_one(ctx.tx.conn())
    .await?;
    let context = context(&mut ctx, locale).await?;
    // Commit before the (slow) answer so no transaction stays open meanwhile.
    ctx.commit().await?;

    let token = jwt::issue_delegation(
        &state.config.auth.jwt_secret,
        user.user_id,
        user.session_id,
        company,
        DELEGATION_TTL_SECS,
    );
    let mut messages: Vec<Value> =
        history.into_iter().map(|(role, content)| json!({ "role": role, "content": content })).collect();
    messages.push(json!({ "role": "user", "content": text }));
    let body = json!({ "messages": messages, "delegation_token": token, "context": context });
    let answer = match call_with_timeout(&state, "/internal/v1/assistant/chat", &body, ANSWER_TIMEOUT).await {
        Ok(v) => serde_json::from_value::<Answer>(v)
            .map_err(|e| AppError::Internal(anyhow::anyhow!("assistant answer: {e}"))),
        Err(e) => Err(e),
    };

    let mut tx = TenantTx::begin(&state.pool, TenantContext::new(user.user_id, company)).await?;
    let (reply, artifacts, tools, outcome, usage) = match answer {
        Ok(a) => {
            let outcome =
                if ["complete", "refused", "truncated"].contains(&a.outcome.as_str()) { a.outcome } else { complete() };
            let reply: String = a.reply.chars().take(40_000).collect();
            (
                reply,
                Value::Array(a.artifacts.into_iter().take(12).collect()),
                Value::Array(a.tools.into_iter().take(40).collect()),
                outcome,
                a.usage,
            )
        }
        Err(e) => {
            // Keep the question; record that no answer came.
            tracing::warn!(error = %e, "assistant answer failed");
            let reply = match &e {
                AppError::Unavailable(_) => "The assistant could not answer just now. Please try again in a moment.",
                _ => "Something went wrong while preparing this answer. Please try again.",
            };
            (reply.to_owned(), json!([]), json!([]), "failed".to_owned(), Usage::default())
        }
    };
    let answer: MessageRow = sqlx::query_as(
        "INSERT INTO assistant_messages
                (company_id, id, conversation_id, role, content, artifacts, tools, outcome, input_tokens, output_tokens)
         VALUES ($1, $2, $3, 'assistant', $4, $5, $6, $7, $8, $9)
         RETURNING id, role, content, artifacts, tools, outcome, created_at",
    )
    .bind(company)
    .bind(Uuid::now_v7())
    .bind(conv.id)
    .bind(reply)
    .bind(&artifacts)
    .bind(&tools)
    .bind(&outcome)
    .bind(usage.input_tokens.clamp(0, i64::from(i32::MAX)) as i32)
    .bind(usage.output_tokens.clamp(0, i64::from(i32::MAX)) as i32)
    .fetch_one(tx.conn())
    .await?;
    let row: (Uuid, String, DateTime<Utc>, DateTime<Utc>) = sqlx::query_as(
        "UPDATE assistant_conversations SET updated_at = now() WHERE id = $1
         RETURNING id, title, created_at, updated_at",
    )
    .bind(conv.id)
    .fetch_one(tx.conn())
    .await?;
    // The audit trail records that a question was asked and what was looked
    // up, never the question or the answer.
    let event = crate::audit::AuditEvent::new("assistant.asked", "assistant_conversation")
        .company(company)
        .by_user(user.user_id)
        .resource(conv.id)
        .changes(json!({ "outcome": outcome, "tools": tools }))
        .request(meta.request_id.clone(), meta.ip, meta.user_agent.clone());
    crate::audit::record(tx.conn(), &event).await?;
    tx.commit().await?;
    Ok(Json(AskResponse { conversation: conversation(row), question: message(question), answer: message(answer) }))
}

/// What the model needs to know about the asker (no permissions: the API
/// enforces those on every lookup).
async fn context(ctx: &mut CompanyCtx, locale: &str) -> AppResult<Value> {
    let (name, company, currency, timezone): (String, String, String, String) = sqlx::query_as(
        "SELECT u.full_name, c.name, c.currency, c.timezone FROM users u, companies c
          WHERE u.id = $1 AND c.id = $2",
    )
    .bind(ctx.user.user_id)
    .bind(ctx.company_id())
    .fetch_one(ctx.tx.conn())
    .await?;
    let today = crate::sales::today(ctx).await?;
    Ok(json!({
        "user_name": name,
        "company_name": company,
        "currency": currency,
        "timezone": timezone,
        "today": today,
        "locale": locale,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_listed_reads_are_delegable() {
        assert!(delegable(&Method::GET, "leads"));
        assert!(delegable(&Method::GET, "leads/0190"));
        assert!(delegable(&Method::POST, "analytics/query"));
        assert!(!delegable(&Method::POST, "leads"), "writes are never delegated");
        assert!(!delegable(&Method::DELETE, "leads/0190"));
        assert!(!delegable(&Method::PATCH, "tasks/1"));
        assert!(!delegable(&Method::POST, "analytics/export"), "exports stay with people");
        assert!(!delegable(&Method::GET, "employees/1/compensation"), "pay is never delegated");
        assert!(!delegable(&Method::GET, "me/sessions"));
        assert!(!delegable(&Method::GET, "audit-logs"));
        assert!(!delegable(&Method::GET, "leadsx"), "prefixes match whole segments");
        assert!(!delegable(&Method::GET, "leads/../me/sessions"));
        assert!(!delegable(&Method::GET, "leads/%2e%2e/me"));
        assert!(!delegable(&Method::GET, "/leads"));
        assert!(!delegable(&Method::GET, ""));
    }

    #[test]
    fn titles_come_from_the_first_line() {
        assert_eq!(title_from("\n  How many leads?\nmore"), "How many leads?");
        assert_eq!(title_from(&"a".repeat(80)).chars().count(), 61);
    }
}
