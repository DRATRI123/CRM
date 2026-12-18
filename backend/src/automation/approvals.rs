//! Approvals: the `request_approval` step asks people to approve before a
//! run continues. Approvers decide from their inbox; the decision that
//! settles a request re-queues the run (approved) or ends it (rejected).

use std::collections::HashMap;

use axum::{
    Json,
    extract::{Path, Query, State},
};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::render;
use crate::{
    AppState,
    auth::invalid,
    authz::catalog::AUTOMATION_WORKFLOWS_VIEW,
    company::{CompanyCtx, clean_optional},
    crm::paging,
    error::{AppError, AppResult},
    http::client::ClientMeta,
    mail::OutgoingMail,
};

/// Where an approval step runs.
pub struct Opening<'a> {
    pub run: Uuid,
    pub step_index: i32,
    pub workflow_id: Uuid,
    pub record_type: &'a str,
    pub record_id: Uuid,
}

fn cfg_str<'a>(c: &'a Value, k: &str) -> Option<&'a str> {
    c.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

fn link(state: &AppState, id: Uuid) -> String {
    format!("{}/approvals?id={id}", state.config.public_web_url.trim_end_matches('/'))
}

async fn email_of(ctx: &mut CompanyCtx, user: Uuid) -> AppResult<Option<(String, String)>> {
    Ok(sqlx::query_as("SELECT email, coalesce(display_name, full_name) FROM users WHERE id = $1")
        .bind(user)
        .fetch_optional(ctx.tx.conn())
        .await?)
}

fn ask_mail(state: &AppState, to: String, id: Uuid, title: &str, label: &str, details: Option<&str>) -> OutgoingMail {
    let subject: String = format!("Approval needed: {title}").replace(['\r', '\n'], " ").chars().take(200).collect();
    let mut body = format!("Your approval is needed: {title}\nRecord: {label}\n");
    if let Some(d) = details {
        body.push('\n');
        body.push_str(d);
        body.push('\n');
    }
    body.push_str(&format!("\nApprove or reject:\n{}\n", link(state, id)));
    OutgoingMail { to, subject, body }
}

/// Run the step: resolve approvers, open the request, and say how long to park.
pub async fn open(
    ctx: &mut CompanyCtx,
    state: &AppState,
    at: &Opening<'_>,
    now: &Value,
    c: &Value,
) -> AppResult<(DateTime<Utc>, String, Value, Vec<OutgoingMail>)> {
    let owner = now.get("owner_user_id").and_then(Value::as_str).and_then(|s| Uuid::parse_str(s).ok());
    let mut approvers: Vec<Uuid> = Vec::new();
    for v in c.get("approvers").and_then(Value::as_array).into_iter().flatten() {
        let who = match v.as_str() {
            Some("owner") => owner,
            Some("owner_manager") => match owner {
                Some(o) => {
                    sqlx::query_scalar(
                        "SELECT mm.user_id FROM company_memberships m
                       JOIN company_memberships mm ON mm.id = m.reports_to_id
                      WHERE m.user_id = $1 AND m.status = 'active' AND mm.status = 'active'",
                    )
                    .bind(o)
                    .fetch_optional(ctx.tx.conn())
                    .await?
                }
                None => None,
            },
            Some(s) => Uuid::parse_str(s).ok(),
            None => None,
        };
        if let Some(u) = who
            && !approvers.contains(&u)
        {
            let active: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM company_memberships WHERE user_id = $1 AND status = 'active' AND company_id = app_current_company())",
            )
            .bind(u)
            .fetch_one(ctx.tx.conn())
            .await?;
            if active {
                approvers.push(u);
            }
        }
    }
    if approvers.is_empty() {
        return Err(invalid("approvers", "none of the approvers is an active member (does the owner have a manager?)"));
    }
    let mode = cfg_str(c, "mode").unwrap_or("any").to_owned();
    let title: String = render(cfg_str(c, "title").unwrap_or("Approval"), now).chars().take(200).collect();
    let title = if title.trim().is_empty() { "Approval".to_owned() } else { title.trim().to_owned() };
    let details = cfg_str(c, "details").map(|d| render(d, now).chars().take(4000).collect::<String>());
    let label = ["full_name", "display_name", "title"]
        .iter()
        .find_map(|k| now.get(*k).and_then(Value::as_str))
        .unwrap_or("")
        .to_owned();
    let expires = c.get("expires_in_days").and_then(Value::as_i64).map(|d| Utc::now() + Duration::days(d));
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO approval_requests (company_id, run_id, step_index, workflow_id, record_type, record_id, record_label,
                                        title, details, mode, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11) RETURNING id",
    )
    .bind(ctx.company_id())
    .bind(at.run)
    .bind(at.step_index)
    .bind(at.workflow_id)
    .bind(at.record_type)
    .bind(at.record_id)
    .bind(&label)
    .bind(&title)
    .bind(&details)
    .bind(&mode)
    .bind(expires)
    .fetch_one(ctx.tx.conn())
    .await?;
    let mut names = Vec::new();
    let mut mails = Vec::new();
    for (i, u) in approvers.iter().enumerate() {
        sqlx::query(
            "INSERT INTO approval_steps (company_id, request_id, position, approver_user_id) VALUES ($1, $2, $3, $4)",
        )
        .bind(ctx.company_id())
        .bind(id)
        .bind(i32::try_from(i).unwrap_or(0))
        .bind(u)
        .execute(ctx.tx.conn())
        .await?;
        if let Some((email, name)) = email_of(ctx, *u).await? {
            // In sequence, only the first approver is asked now.
            if mode != "sequence" || i == 0 {
                mails.push(ask_mail(state, email, id, &title, &label, details.as_deref()));
                crate::notify::push(
                    ctx.tx.conn(),
                    None,
                    *u,
                    "approval.requested",
                    &format!("Approval needed: {title}"),
                    Some(&label),
                    &format!("/approvals?id={id}"),
                )
                .await?;
            }
            names.push(name);
        }
    }
    let until = expires.unwrap_or_else(|| Utc::now() + Duration::days(36_500));
    let msg = format!("waiting for approval from {}", names.join(", "));
    Ok((until, msg, json!({ "request_id": id, "approvers": approvers, "mode": mode }), mails))
}

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct Approver {
    #[serde(skip)]
    pub request_id: Uuid,
    pub position: i32,
    pub user_id: Uuid,
    pub name: String,
    pub decision: Option<String>,
    pub comment: Option<String>,
    pub decided_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct Approval {
    pub id: Uuid,
    pub title: String,
    pub details: Option<String>,
    pub workflow_id: Uuid,
    pub workflow_name: String,
    pub run_id: Uuid,
    pub record_type: String,
    pub record_id: Uuid,
    pub record_label: Option<String>,
    /// `any`, `all` or `sequence`.
    pub mode: String,
    /// `pending`, `approved`, `rejected`, `expired` or `cancelled`.
    pub status: String,
    pub expires_at: Option<DateTime<Utc>>,
    pub decided_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub version: i32,
    #[sqlx(skip)]
    pub approvers: Vec<Approver>,
    /// The caller can decide now.
    #[sqlx(skip)]
    pub my_turn: bool,
}

const SELECT: &str = "SELECT a.id, a.title, a.details, a.workflow_id, w.name AS workflow_name, a.run_id, a.record_type,
        a.record_id, a.record_label, a.mode, a.status, a.expires_at, a.decided_at, a.created_at, a.version
   FROM approval_requests a JOIN workflows w ON w.id = a.workflow_id";

/// The approver whose turn it is in a sequence, if any.
fn next_in_line(approvers: &[Approver]) -> Option<&Approver> {
    approvers.iter().filter(|a| a.decision.is_none()).min_by_key(|a| a.position)
}

async fn fill(ctx: &mut CompanyCtx, list: &mut [Approval]) -> AppResult<()> {
    let ids: Vec<Uuid> = list.iter().map(|a| a.id).collect();
    let rows: Vec<Approver> = sqlx::query_as(
        "SELECT s.request_id, s.position, s.approver_user_id AS user_id, coalesce(u.display_name, u.full_name) AS name,
                s.decision, s.comment, s.decided_at
           FROM approval_steps s JOIN users u ON u.id = s.approver_user_id
          WHERE s.request_id = ANY($1) ORDER BY s.position",
    )
    .bind(&ids)
    .fetch_all(ctx.tx.conn())
    .await?;
    let mut by: HashMap<Uuid, Vec<Approver>> = HashMap::new();
    for r in rows {
        by.entry(r.request_id).or_default().push(r);
    }
    let me = ctx.user.user_id;
    for a in list.iter_mut() {
        a.approvers = by.remove(&a.id).unwrap_or_default();
        let mine = a.approvers.iter().find(|x| x.user_id == me && x.decision.is_none());
        a.my_turn = a.status == "pending"
            && mine.is_some()
            && (a.mode != "sequence" || next_in_line(&a.approvers).is_some_and(|n| n.user_id == me));
    }
    Ok(())
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct ApprovalQuery {
    /// `mine` (default: waiting for me), `decided` (ones I took part in) or
    /// `all` (every request; needs `automation.workflows.view`).
    #[serde(rename = "box")]
    pub inbox: Option<String>,
    /// With `all`: one status.
    pub status: Option<String>,
    pub page: Option<i64>,
    pub per_page: Option<i64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ApprovalPage {
    pub data: Vec<Approval>,
    pub total: i64,
    pub page: i64,
    pub per_page: i64,
    /// Requests waiting for the caller's decision now.
    pub waiting_for_me: i64,
    pub can_view_all: bool,
}

#[utoipa::path(get, path = "/api/v1/approvals", tag = "automation", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ApprovalQuery),
    responses((status = 200, body = ApprovalPage), (status = 403)))]
pub async fn list(mut ctx: CompanyCtx, Query(q): Query<ApprovalQuery>) -> AppResult<Json<ApprovalPage>> {
    let can_view_all = ctx.principal.decide(&AUTOMATION_WORKFLOWS_VIEW).is_allowed();
    let inbox = q.inbox.as_deref().unwrap_or("mine");
    let me = ctx.user.user_id;
    let filter = match inbox {
        "mine" => {
            "a.status = 'pending' AND EXISTS (SELECT 1 FROM approval_steps s WHERE s.request_id = a.id
                AND s.approver_user_id = $1 AND s.decision IS NULL)"
        }
        "decided" => {
            "EXISTS (SELECT 1 FROM approval_steps s WHERE s.request_id = a.id AND s.approver_user_id = $1)
             AND (a.status <> 'pending' OR EXISTS (SELECT 1 FROM approval_steps s WHERE s.request_id = a.id
                  AND s.approver_user_id = $1 AND s.decision IS NOT NULL))"
        }
        "all" => {
            ctx.principal.require(&AUTOMATION_WORKFLOWS_VIEW)?;
            "($1::uuid IS NOT NULL)"
        }
        _ => return Err(invalid("box", "must be mine, decided or all")),
    };
    let status = q.status.filter(|s| !s.is_empty());
    let (page, per_page, offset) = paging(q.page, q.per_page);
    let total: i64 = sqlx::query_scalar(&format!(
        "SELECT count(*) FROM approval_requests a WHERE {filter} AND ($2::text IS NULL OR a.status = $2)"
    ))
    .bind(me)
    .bind(&status)
    .fetch_one(ctx.tx.conn())
    .await?;
    let mut data: Vec<Approval> = sqlx::query_as(&format!(
        "{SELECT} WHERE {filter} AND ($2::text IS NULL OR a.status = $2)
          ORDER BY (a.status = 'pending') DESC, a.created_at DESC LIMIT $3 OFFSET $4"
    ))
    .bind(me)
    .bind(&status)
    .bind(per_page)
    .bind(offset)
    .fetch_all(ctx.tx.conn())
    .await?;
    fill(&mut ctx, &mut data).await?;
    let waiting_for_me = waiting_count(&mut ctx).await?;
    ctx.commit().await?;
    Ok(Json(ApprovalPage { data, total, page, per_page, waiting_for_me, can_view_all }))
}

async fn waiting_count(ctx: &mut CompanyCtx) -> AppResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM approval_requests a JOIN approval_steps s ON s.request_id = a.id
          WHERE a.status = 'pending' AND s.approver_user_id = $1 AND s.decision IS NULL
            AND (a.mode <> 'sequence' OR s.position = (SELECT min(x.position) FROM approval_steps x
                                                        WHERE x.request_id = a.id AND x.decision IS NULL))",
    )
    .bind(ctx.user.user_id)
    .fetch_one(ctx.tx.conn())
    .await?)
}

/// Visible to its approvers and to people who can see workflows.
async fn load(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<Approval> {
    let mut a: Approval = sqlx::query_as(&format!("{SELECT} WHERE a.id = $1"))
        .bind(id)
        .fetch_optional(ctx.tx.conn())
        .await?
        .ok_or(AppError::NotFound)?;
    let mut one = [a];
    fill(ctx, &mut one).await?;
    [a] = one;
    let me = ctx.user.user_id;
    if !a.approvers.iter().any(|x| x.user_id == me) && !ctx.principal.decide(&AUTOMATION_WORKFLOWS_VIEW).is_allowed() {
        return Err(AppError::NotFound);
    }
    Ok(a)
}

#[utoipa::path(get, path = "/api/v1/approvals/{id}", tag = "automation", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path, description = "Approval id")),
    responses((status = 200, body = Approval), (status = 404)))]
pub async fn get(mut ctx: CompanyCtx, Path(id): Path<Uuid>) -> AppResult<Json<Approval>> {
    let a = load(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(a))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct Decide {
    /// `approved` or `rejected`.
    pub decision: String,
    #[serde(default)]
    pub comment: Option<String>,
}

#[utoipa::path(post, path = "/api/v1/approvals/{id}/decide", tag = "automation", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path, description = "Approval id")),
    request_body = Decide,
    responses((status = 200, body = Approval), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn decide(
    State(state): State<AppState>,
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<Decide>,
) -> AppResult<Json<Approval>> {
    if req.decision != "approved" && req.decision != "rejected" {
        return Err(invalid("decision", "must be approved or rejected"));
    }
    let comment = clean_optional("comment", req.comment.as_deref().unwrap_or(""), 1000)?;
    // Serialise decisions on one request.
    sqlx::query("SELECT 1 FROM approval_requests WHERE id = $1 FOR UPDATE").bind(id).execute(ctx.tx.conn()).await?;
    let a = load(&mut ctx, id).await?;
    let me = ctx.user.user_id;
    if a.status != "pending" {
        return Err(AppError::Conflict(format!("this request is already {}", a.status)));
    }
    if !a.approvers.iter().any(|x| x.user_id == me) {
        return Err(AppError::Forbidden("you are not an approver of this request".into()));
    }
    if !a.my_turn {
        return Err(AppError::Conflict("it is not your turn to decide, or you already have".into()));
    }
    sqlx::query(
        "UPDATE approval_steps SET decision = $3, comment = $4, decided_at = now()
          WHERE request_id = $1 AND approver_user_id = $2",
    )
    .bind(id)
    .bind(me)
    .bind(&req.decision)
    .bind(&comment)
    .execute(ctx.tx.conn())
    .await?;
    let a = load(&mut ctx, id).await?;
    let my_name = a.approvers.iter().find(|x| x.user_id == me).map(|x| x.name.clone()).unwrap_or_default();
    let all_approved = a.approvers.iter().all(|x| x.decision.as_deref() == Some("approved"));
    let settled = match (a.mode.as_str(), req.decision.as_str()) {
        (_, "rejected") | ("any", _) => Some(req.decision.as_str()),
        _ if all_approved => Some("approved"),
        _ => None,
    };
    let mut mails = Vec::new();
    match settled {
        Some(outcome) => {
            sqlx::query("UPDATE approval_requests SET status = $2, decided_at = now() WHERE id = $1")
                .bind(id)
                .bind(outcome)
                .execute(ctx.tx.conn())
                .await?;
            let note = comment.as_deref().map(|c| format!(": {c}")).unwrap_or_default();
            let (status, msg, run_sql) = if outcome == "approved" {
                (
                    "succeeded",
                    format!("approved by {my_name}{note}"),
                    "UPDATE workflow_runs SET status = 'queued', next_attempt_at = now() WHERE id = $1 AND status = 'waiting'",
                )
            } else {
                (
                    "skipped",
                    format!("rejected by {my_name}{note}; stopped here"),
                    "UPDATE workflow_runs SET status = 'succeeded', finished_at = now(), locked_until = NULL
                      WHERE id = $1 AND status = 'waiting'",
                )
            };
            sqlx::query(
                "INSERT INTO workflow_step_logs (company_id, run_id, step_index, step_type, attempt, status, message, output)
                 SELECT $1, $2, step_index, 'request_approval', 1, $3, $4, jsonb_build_object('request_id', id)
                   FROM approval_requests WHERE id = $5",
            )
            .bind(ctx.company_id())
            .bind(a.run_id)
            .bind(status)
            .bind(msg.chars().take(1000).collect::<String>())
            .bind(id)
            .execute(ctx.tx.conn())
            .await?;
            sqlx::query(run_sql).bind(a.run_id).execute(ctx.tx.conn()).await?;
        }
        None if a.mode == "sequence" => {
            if let Some(next) = next_in_line(&a.approvers)
                && let Some((email, _)) = email_of(&mut ctx, next.user_id).await?
            {
                crate::notify::push(
                    ctx.tx.conn(),
                    None,
                    next.user_id,
                    "approval.requested",
                    &format!("Approval needed: {}", a.title),
                    a.record_label.as_deref(),
                    &format!("/approvals?id={id}"),
                )
                .await?;
                mails.push(ask_mail(
                    &state,
                    email,
                    id,
                    &a.title,
                    a.record_label.as_deref().unwrap_or(""),
                    a.details.as_deref(),
                ));
            }
        }
        None => {}
    }
    ctx.audit(
        &meta,
        "automation.approval.decided",
        "approval_request",
        id,
        json!({ "decision": req.decision, "settled": settled, "title": a.title }),
    )
    .await?;
    let a = load(&mut ctx, id).await?;
    ctx.commit().await?;
    for m in mails {
        if let Err(e) = state.mailer.send(m).await {
            tracing::warn!(error = %e, "approval email");
        }
    }
    Ok(Json(a))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ApprovalCount {
    pub waiting_for_me: i64,
}

/// How many requests wait for the caller (for the navigation badge).
#[utoipa::path(get, path = "/api/v1/approvals/count", tag = "automation", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 200, body = ApprovalCount)))]
pub async fn count(mut ctx: CompanyCtx) -> AppResult<Json<ApprovalCount>> {
    let waiting_for_me = waiting_count(&mut ctx).await?;
    ctx.commit().await?;
    Ok(Json(ApprovalCount { waiting_for_me }))
}
