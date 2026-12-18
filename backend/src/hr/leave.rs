//! Leave: types with yearly allowances, balances, requests and approvals.
//!
//! Requested days exclude the person's weekly days off and the holidays of
//! their branch. Allowances are per calendar year: a request may not cross
//! into the next year, and pending + approved days may not exceed it.

use std::collections::HashSet;

use axum::{
    Json,
    extract::{Path, Query},
    http::StatusCode,
};
use chrono::{DateTime, Datelike, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::{Subject, holidays_between, is_unique_violation, local_now, shift_for, subject};
use crate::{
    auth::invalid,
    authz::catalog::{HR_LEAVE_APPROVE, HR_LEAVE_CONFIGURE, HR_LEAVE_VIEW},
    company::{CompanyCtx, clean_code, clean_optional, clean_required, diff, stale},
    error::{AppError, AppResult},
    http::client::ClientMeta,
};

// ---------------------------------------------------------------------------
// Day counting
// ---------------------------------------------------------------------------

/// Leave days between two dates inclusive, skipping weekly days off
/// (0 = Sunday) and holidays. A half day counts 0.5.
pub fn count_days(
    start: NaiveDate,
    end: NaiveDate,
    half_day: bool,
    weekly_off: &[i16],
    holidays: &HashSet<NaiveDate>,
) -> f64 {
    let n = start
        .iter_days()
        .take_while(|d| *d <= end)
        .filter(|d| !weekly_off.contains(&(d.weekday().num_days_from_sunday() as i16)) && !holidays.contains(d))
        .count() as f64;
    if half_day { n * 0.5 } else { n }
}

// ---------------------------------------------------------------------------
// Leave types
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct LeaveType {
    pub id: Uuid,
    pub name: String,
    pub code: String,
    /// Days per calendar year; `null` = no limit.
    pub annual_allowance: Option<f64>,
    pub is_paid: bool,
    pub color: String,
    pub is_active: bool,
    pub version: i32,
}

const TYPE_SELECT: &str = "SELECT id, name, code, annual_allowance::float8 AS annual_allowance, is_paid, color, is_active, version FROM leave_types";

fn clean_allowance(a: Option<f64>) -> AppResult<Option<f64>> {
    match a {
        Some(v) if !(0.0..=366.0).contains(&v) || (v * 2.0).fract() != 0.0 => {
            Err(invalid("annual_allowance", "must be 0–366 in steps of 0.5"))
        }
        v => Ok(v),
    }
}

fn clean_color(c: &str) -> AppResult<String> {
    let c = c.trim();
    if c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(c.to_uppercase())
    } else {
        Err(invalid("color", "must look like #0F6E5F"))
    }
}

/// Leave types (visible to every member).
#[utoipa::path(get, path = "/api/v1/leave-types", tag = "hr", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 200, body = Vec<LeaveType>)))]
pub async fn list_types(mut ctx: CompanyCtx) -> AppResult<Json<Vec<LeaveType>>> {
    let rows = sqlx::query_as(&format!("{TYPE_SELECT} ORDER BY is_active DESC, name")).fetch_all(ctx.tx.conn()).await?;
    ctx.commit().await?;
    Ok(Json(rows))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateLeaveType {
    pub name: String,
    pub code: String,
    #[serde(default)]
    pub annual_allowance: Option<f64>,
    #[serde(default = "yes")]
    pub is_paid: bool,
    #[serde(default)]
    pub color: Option<String>,
}

fn yes() -> bool {
    true
}

#[utoipa::path(post, path = "/api/v1/leave-types", tag = "hr", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")), request_body = CreateLeaveType,
    responses((status = 201, body = LeaveType), (status = 403), (status = 422)))]
pub async fn create_type(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Json(req): Json<CreateLeaveType>,
) -> AppResult<(StatusCode, Json<LeaveType>)> {
    ctx.principal.require(&HR_LEAVE_CONFIGURE)?;
    let name = clean_required("name", &req.name, 100)?;
    let code = clean_code("code", &req.code)?;
    if code.len() > 16 {
        return Err(invalid("code", "use at most 16 characters"));
    }
    let allowance = clean_allowance(req.annual_allowance)?;
    let color = clean_color(req.color.as_deref().unwrap_or("#0F6E5F"))?;
    let id: Uuid = match sqlx::query_scalar(
        "INSERT INTO leave_types (company_id, name, code, annual_allowance, is_paid, color)
         VALUES ($1, $2, $3, $4::numeric, $5, $6) RETURNING id",
    )
    .bind(ctx.company_id())
    .bind(&name)
    .bind(&code)
    .bind(allowance)
    .bind(req.is_paid)
    .bind(&color)
    .fetch_one(ctx.tx.conn())
    .await
    {
        Ok(id) => id,
        Err(e) if is_unique_violation(&e) => return Err(invalid("code", "another leave type uses this code")),
        Err(e) => return Err(e.into()),
    };
    ctx.audit(
        &meta,
        "hr.leave_type.created",
        "leave_type",
        id,
        json!({ "name": name, "code": code, "annual_allowance": allowance }),
    )
    .await?;
    let t = sqlx::query_as(&format!("{TYPE_SELECT} WHERE id = $1")).bind(id).fetch_one(ctx.tx.conn()).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(t)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateLeaveType {
    pub version: i32,
    pub name: Option<String>,
    /// Send `null` explicitly to remove the limit.
    #[serde(default, deserialize_with = "crate::company::nullable")]
    #[schema(value_type = Option<f64>)]
    pub annual_allowance: Option<Option<f64>>,
    pub is_paid: Option<bool>,
    pub color: Option<String>,
    pub is_active: Option<bool>,
}

#[utoipa::path(patch, path = "/api/v1/leave-types/{id}", tag = "hr", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    request_body = UpdateLeaveType,
    responses((status = 200, body = LeaveType), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn update_type(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<UpdateLeaveType>,
) -> AppResult<Json<LeaveType>> {
    ctx.principal.require(&HR_LEAVE_CONFIGURE)?;
    let before: LeaveType = sqlx::query_as(&format!("{TYPE_SELECT} WHERE id = $1"))
        .bind(id)
        .fetch_optional(ctx.tx.conn())
        .await?
        .ok_or(AppError::NotFound)?;
    if before.version != req.version {
        return Err(stale());
    }
    let name = match &req.name {
        Some(n) => clean_required("name", n, 100)?,
        None => before.name.clone(),
    };
    let allowance = match req.annual_allowance {
        Some(a) => clean_allowance(a)?,
        None => before.annual_allowance,
    };
    let is_paid = req.is_paid.unwrap_or(before.is_paid);
    let color = match &req.color {
        Some(c) => clean_color(c)?,
        None => before.color.clone(),
    };
    let is_active = req.is_active.unwrap_or(before.is_active);
    sqlx::query(
        "UPDATE leave_types SET name = $2, annual_allowance = $3::numeric, is_paid = $4, color = $5, is_active = $6
          WHERE id = $1 AND version = $7",
    )
    .bind(id)
    .bind(&name)
    .bind(allowance)
    .bind(is_paid)
    .bind(&color)
    .bind(is_active)
    .bind(req.version)
    .execute(ctx.tx.conn())
    .await
    .map(|r| r.rows_affected())
    .and_then(|n| if n == 0 { Err(sqlx::Error::RowNotFound) } else { Ok(()) })
    .map_err(|e| if matches!(e, sqlx::Error::RowNotFound) { stale() } else { e.into() })?;
    let mut changes = serde_json::Map::new();
    diff(&mut changes, "name", json!(before.name), json!(name));
    diff(&mut changes, "annual_allowance", json!(before.annual_allowance), json!(allowance));
    diff(&mut changes, "is_paid", json!(before.is_paid), json!(is_paid));
    diff(&mut changes, "color", json!(before.color), json!(color));
    diff(&mut changes, "is_active", json!(before.is_active), json!(is_active));
    if !changes.is_empty() {
        ctx.audit(&meta, "hr.leave_type.updated", "leave_type", id, changes.into()).await?;
    }
    let t = sqlx::query_as(&format!("{TYPE_SELECT} WHERE id = $1")).bind(id).fetch_one(ctx.tx.conn()).await?;
    ctx.commit().await?;
    Ok(Json(t))
}

// ---------------------------------------------------------------------------
// Balances
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct LeaveBalance {
    pub leave_type_id: Uuid,
    pub name: String,
    pub code: String,
    pub color: String,
    pub is_paid: bool,
    pub annual_allowance: Option<f64>,
    /// Approved days this year.
    pub used: f64,
    /// Days waiting for approval.
    pub pending: f64,
    /// `allowance − used − pending`; `null` when unlimited.
    pub available: Option<f64>,
}

async fn balances_for(ctx: &mut CompanyCtx, membership: Uuid, year: i32) -> AppResult<Vec<LeaveBalance>> {
    Ok(sqlx::query_as(
        "SELECT t.id AS leave_type_id, t.name, t.code, t.color, t.is_paid, t.annual_allowance::float8 AS annual_allowance,
                coalesce(sum(r.days) FILTER (WHERE r.status = 'approved'), 0)::float8 AS used,
                coalesce(sum(r.days) FILTER (WHERE r.status = 'pending'), 0)::float8 AS pending,
                (t.annual_allowance - coalesce(sum(r.days) FILTER (WHERE r.status IN ('approved', 'pending')), 0))::float8
                    AS available
           FROM leave_types t
           LEFT JOIN leave_requests r ON r.leave_type_id = t.id AND r.membership_id = $1
                 AND r.start_date >= make_date($2, 1, 1) AND r.start_date < make_date($2 + 1, 1, 1)
          WHERE t.is_active OR r.id IS NOT NULL
          GROUP BY t.id
          ORDER BY t.name",
    )
    .bind(membership)
    .bind(year)
    .fetch_all(ctx.tx.conn())
    .await?)
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct BalanceQuery {
    /// Default: the caller.
    pub membership_id: Option<Uuid>,
    /// Default: the current year.
    pub year: Option<i32>,
}

#[utoipa::path(get, path = "/api/v1/leave/balances", tag = "hr", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), BalanceQuery),
    responses((status = 200, body = Vec<LeaveBalance>), (status = 403)))]
pub async fn balances(mut ctx: CompanyCtx, Query(q): Query<BalanceQuery>) -> AppResult<Json<Vec<LeaveBalance>>> {
    let id = q.membership_id.unwrap_or(ctx.principal.membership_id);
    let s = subject(&mut ctx, id).await?;
    if !s.self_or(&ctx, &HR_LEAVE_VIEW) {
        return Err(AppError::Forbidden("`hr.leave.view` does not cover this person".into()));
    }
    let year = match q.year {
        Some(y) => y,
        None => local_now(&mut ctx).await?.year(),
    };
    let rows = balances_for(&mut ctx, id, year).await?;
    ctx.commit().await?;
    Ok(Json(rows))
}

// ---------------------------------------------------------------------------
// Requests
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct LeaveRequest {
    pub id: Uuid,
    pub membership_id: Uuid,
    pub full_name: String,
    pub user_id: Uuid,
    pub branch_id: Option<Uuid>,
    pub department_id: Option<Uuid>,
    pub leave_type_id: Uuid,
    pub leave_type_name: String,
    pub leave_type_color: String,
    pub start_date: NaiveDate,
    pub end_date: NaiveDate,
    pub half_day: bool,
    pub days: f64,
    pub reason: Option<String>,
    /// `pending`, `approved`, `rejected` or `cancelled`.
    pub status: String,
    pub decided_by_name: Option<String>,
    pub decided_at: Option<DateTime<Utc>>,
    pub decision_note: Option<String>,
    pub created_at: DateTime<Utc>,
    pub version: i32,
    /// The caller may approve or reject it.
    #[sqlx(skip)]
    pub can_decide: bool,
    /// The caller may cancel it.
    #[sqlx(skip)]
    pub can_cancel: bool,
}

const REQ_SELECT: &str = "SELECT r.id, r.membership_id, u.full_name, m.user_id, m.branch_id, m.department_id,
        r.leave_type_id, t.name AS leave_type_name, t.color AS leave_type_color, r.start_date, r.end_date, r.half_day,
        r.days::float8 AS days, r.reason, r.status, du.full_name AS decided_by_name, r.decided_at, r.decision_note,
        r.created_at, r.version
   FROM leave_requests r
   JOIN company_memberships m ON m.id = r.membership_id
   JOIN users u ON u.id = m.user_id
   JOIN leave_types t ON t.id = r.leave_type_id
   LEFT JOIN users du ON du.id = r.decided_by";

fn subject_of(r: &LeaveRequest) -> Subject {
    Subject {
        membership_id: r.membership_id,
        user_id: r.user_id,
        full_name: r.full_name.clone(),
        branch_id: r.branch_id,
        department_id: r.department_id,
        status: String::new(),
    }
}

fn annotate(ctx: &CompanyCtx, r: &mut LeaveRequest, today: NaiveDate) {
    let s = subject_of(r);
    let approver = s.permits(ctx, &HR_LEAVE_APPROVE) && (!s.is_self(ctx) || ctx.principal.is_owner);
    r.can_decide = r.status == "pending" && approver;
    r.can_cancel = match r.status.as_str() {
        "pending" => s.is_self(ctx) || approver,
        "approved" => r.start_date > today && (s.is_self(ctx) || approver),
        _ => false,
    };
}

async fn load_request(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<LeaveRequest> {
    let mut r: LeaveRequest = sqlx::query_as(&format!("{REQ_SELECT} WHERE r.id = $1"))
        .bind(id)
        .fetch_optional(ctx.tx.conn())
        .await?
        .ok_or(AppError::NotFound)?;
    let s = subject_of(&r);
    if !s.self_or(ctx, &HR_LEAVE_VIEW) && !s.permits(ctx, &HR_LEAVE_APPROVE) {
        return Err(AppError::NotFound);
    }
    let today = local_now(ctx).await?.date();
    annotate(ctx, &mut r, today);
    Ok(r)
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct RequestQuery {
    /// `mine` (default) or `team`: everyone the caller's `hr.leave.view`
    /// or `hr.leave.approve` covers.
    pub view: Option<String>,
    /// Filter by status.
    pub status: Option<String>,
    /// Requests starting in this year.
    pub year: Option<i32>,
}

#[utoipa::path(get, path = "/api/v1/leave-requests", tag = "hr", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), RequestQuery),
    responses((status = 200, body = Vec<LeaveRequest>), (status = 403), (status = 422)))]
pub async fn list_requests(mut ctx: CompanyCtx, Query(q): Query<RequestQuery>) -> AppResult<Json<Vec<LeaveRequest>>> {
    let team = match q.view.as_deref().unwrap_or("mine") {
        "mine" => false,
        "team" => true,
        _ => return Err(invalid("view", "must be mine or team")),
    };
    if let Some(s) = &q.status
        && !["pending", "approved", "rejected", "cancelled"].contains(&s.as_str())
    {
        return Err(invalid("status", "must be pending, approved, rejected or cancelled"));
    }
    let view = ctx.principal.decide(&HR_LEAVE_VIEW);
    let approve = ctx.principal.decide(&HR_LEAVE_APPROVE);
    if team && !view.is_allowed() && !approve.is_allowed() {
        return Err(AppError::Forbidden("missing permission `hr.leave.view`".into()));
    }
    let today = local_now(&mut ctx).await?.date();
    let mut rows: Vec<LeaveRequest> = sqlx::query_as(&format!(
        "{REQ_SELECT}
          WHERE CASE WHEN $1 THEN (app_scope_permits($2, m.user_id, m.branch_id, m.department_id)
                                   OR app_scope_permits($3, m.user_id, m.branch_id, m.department_id))
                     ELSE r.membership_id = $4 END
            AND ($5::text IS NULL OR r.status = $5)
            AND ($6::int IS NULL OR (r.start_date >= make_date($6, 1, 1) AND r.start_date < make_date($6 + 1, 1, 1)))
          ORDER BY (r.status = 'pending') DESC, r.start_date DESC
          LIMIT 500"
    ))
    .bind(team)
    .bind(view.scope_filter(&ctx.principal))
    .bind(approve.scope_filter(&ctx.principal))
    .bind(ctx.principal.membership_id)
    .bind(&q.status)
    .bind(q.year)
    .fetch_all(ctx.tx.conn())
    .await?;
    for r in &mut rows {
        annotate(&ctx, r, today);
    }
    ctx.commit().await?;
    Ok(Json(rows))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateLeaveRequest {
    pub leave_type_id: Uuid,
    pub start_date: NaiveDate,
    pub end_date: NaiveDate,
    #[serde(default)]
    pub half_day: bool,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Apply for leave.
#[utoipa::path(post, path = "/api/v1/leave-requests", tag = "hr", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")), request_body = CreateLeaveRequest,
    responses((status = 201, body = LeaveRequest), (status = 409), (status = 422)))]
pub async fn create_request(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Json(req): Json<CreateLeaveRequest>,
) -> AppResult<(StatusCode, Json<LeaveRequest>)> {
    if req.end_date < req.start_date {
        return Err(invalid("end_date", "must be on or after the start date"));
    }
    if req.start_date.year() != req.end_date.year() {
        return Err(invalid("end_date", "split leave that crosses into a new year into two requests"));
    }
    if req.half_day && req.start_date != req.end_date {
        return Err(invalid("half_day", "a half day must start and end on the same date"));
    }
    let today = local_now(&mut ctx).await?.date();
    if (req.start_date - today).num_days() > 366 || (today - req.start_date).num_days() > 60 {
        return Err(invalid("start_date", "must be within the past 60 days or the next year"));
    }
    let reason = clean_optional("reason", req.reason.as_deref().unwrap_or(""), 1000)?;
    let me = ctx.principal.membership_id;
    let ty: Option<(Option<f64>, bool, String)> =
        sqlx::query_as("SELECT annual_allowance::float8, is_active, name FROM leave_types WHERE id = $1")
            .bind(req.leave_type_id)
            .fetch_optional(ctx.tx.conn())
            .await?;
    let Some((allowance, true, type_name)) = ty else {
        return Err(invalid("leave_type_id", "choose an active leave type"));
    };
    let shift = shift_for(&mut ctx, me).await?;
    let branch = ctx.principal.branch_id;
    let holidays: HashSet<NaiveDate> =
        holidays_between(&mut ctx, branch, req.start_date, req.end_date).await?.into_iter().collect();
    let days = count_days(req.start_date, req.end_date, req.half_day, &super::weekly_off(shift.as_ref()), &holidays);
    if days == 0.0 {
        return Err(invalid("start_date", "these dates are all days off or holidays"));
    }
    let overlap: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM leave_requests WHERE membership_id = $1 AND status IN ('pending', 'approved')
                          AND start_date <= $3 AND end_date >= $2)",
    )
    .bind(me)
    .bind(req.start_date)
    .bind(req.end_date)
    .fetch_one(ctx.tx.conn())
    .await?;
    if overlap {
        return Err(AppError::Conflict("you already have leave on some of these dates".into()));
    }
    if let Some(limit) = allowance {
        let taken: f64 = sqlx::query_scalar(
            "SELECT coalesce(sum(days), 0)::float8 FROM leave_requests
              WHERE membership_id = $1 AND leave_type_id = $2 AND status IN ('pending', 'approved')
                AND start_date >= make_date($3, 1, 1) AND start_date < make_date($3 + 1, 1, 1)",
        )
        .bind(me)
        .bind(req.leave_type_id)
        .bind(req.start_date.year())
        .fetch_one(ctx.tx.conn())
        .await?;
        if taken + days > limit {
            return Err(invalid(
                "leave_type_id",
                &format!("only {} of {limit} days left for {type_name} this year", (limit - taken).max(0.0)),
            ));
        }
    }
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO leave_requests (company_id, membership_id, leave_type_id, start_date, end_date, half_day, days, reason)
         VALUES ($1, $2, $3, $4, $5, $6, $7::numeric, $8) RETURNING id",
    )
    .bind(ctx.company_id())
    .bind(me)
    .bind(req.leave_type_id)
    .bind(req.start_date)
    .bind(req.end_date)
    .bind(req.half_day)
    .bind(days)
    .bind(&reason)
    .fetch_one(ctx.tx.conn())
    .await?;
    ctx.audit(
        &meta,
        "hr.leave.requested",
        "leave_request",
        id,
        json!({ "type": type_name, "start_date": req.start_date, "end_date": req.end_date, "days": days }),
    )
    .await?;
    let r = load_request(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(r)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct Decision {
    pub version: i32,
    pub approve: bool,
    #[serde(default)]
    pub note: Option<String>,
}

/// Approve or reject a pending request (not your own).
#[utoipa::path(post, path = "/api/v1/leave-requests/{id}/decision", tag = "hr", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    request_body = Decision,
    responses((status = 200, body = LeaveRequest), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn decide(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<Decision>,
) -> AppResult<Json<LeaveRequest>> {
    let r = load_request(&mut ctx, id).await?;
    subject_of(&r).others_only(&ctx, &HR_LEAVE_APPROVE)?;
    if r.status != "pending" {
        return Err(AppError::Conflict(format!("this request is already {}", r.status)));
    }
    if r.version != req.version {
        return Err(stale());
    }
    let note = clean_optional("note", req.note.as_deref().unwrap_or(""), 1000)?;
    if req.approve {
        let over: Option<f64> = sqlx::query_scalar(
            "SELECT (coalesce(sum(o.days), 0) + $3::numeric - t.annual_allowance)::float8
               FROM leave_types t
               LEFT JOIN leave_requests o ON o.leave_type_id = t.id AND o.membership_id = $2 AND o.status = 'approved'
                    AND o.start_date >= make_date($4, 1, 1) AND o.start_date < make_date($4 + 1, 1, 1)
              WHERE t.id = $1
              GROUP BY t.annual_allowance",
        )
        .bind(r.leave_type_id)
        .bind(r.membership_id)
        .bind(r.days)
        .bind(r.start_date.year())
        .fetch_one(ctx.tx.conn())
        .await?;
        if over.is_some_and(|o| o > 0.0) {
            return Err(AppError::Conflict("approving this would exceed the yearly allowance".into()));
        }
    }
    let status = if req.approve { "approved" } else { "rejected" };
    let n = sqlx::query(
        "UPDATE leave_requests SET status = $2, decided_by = $3, decided_at = now(), decision_note = $4
          WHERE id = $1 AND version = $5 AND status = 'pending'",
    )
    .bind(id)
    .bind(status)
    .bind(ctx.user.user_id)
    .bind(&note)
    .bind(req.version)
    .execute(ctx.tx.conn())
    .await?;
    if n.rows_affected() == 0 {
        return Err(stale());
    }
    ctx.audit(
        &meta,
        &format!("hr.leave.{status}"),
        "leave_request",
        id,
        json!({ "member": r.full_name, "days": r.days, "note": note }),
    )
    .await?;
    let r = load_request(&mut ctx, id).await?;
    let me = ctx.user.user_id;
    let range = if r.start_date == r.end_date {
        r.start_date.to_string()
    } else {
        format!("{} – {}", r.start_date, r.end_date)
    };
    crate::notify::push(
        ctx.tx.conn(),
        Some(me),
        r.user_id,
        "leave.decided",
        &format!("Leave {status}: {} ({range})", r.leave_type_name),
        note.as_deref(),
        "/hr/leave",
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(r))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CancelRequest {
    pub version: i32,
}

/// Withdraw a pending request, or cancel approved leave that has not started.
#[utoipa::path(post, path = "/api/v1/leave-requests/{id}/cancel", tag = "hr", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    request_body = CancelRequest,
    responses((status = 200, body = LeaveRequest), (status = 403), (status = 404), (status = 409)))]
pub async fn cancel(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<CancelRequest>,
) -> AppResult<Json<LeaveRequest>> {
    let r = load_request(&mut ctx, id).await?;
    if !r.can_cancel {
        return Err(if matches!(r.status.as_str(), "pending" | "approved") {
            AppError::Forbidden("you cannot cancel this request".into())
        } else {
            AppError::Conflict(format!("this request is already {}", r.status))
        });
    }
    if r.version != req.version {
        return Err(stale());
    }
    let n = sqlx::query("UPDATE leave_requests SET status = 'cancelled' WHERE id = $1 AND version = $2")
        .bind(id)
        .bind(req.version)
        .execute(ctx.tx.conn())
        .await?;
    if n.rows_affected() == 0 {
        return Err(stale());
    }
    ctx.audit(&meta, "hr.leave.cancelled", "leave_request", id, json!({ "member": r.full_name, "was": r.status }))
        .await?;
    let r = load_request(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(r))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn days_skip_weekly_off_and_holidays() {
        // Mon 2026-12-14 .. Sun 2026-12-20, Sunday off.
        let none = HashSet::new();
        assert_eq!(count_days(d("2026-12-14"), d("2026-12-20"), false, &[0], &none), 6.0);
        // Saturday and Sunday off.
        assert_eq!(count_days(d("2026-12-14"), d("2026-12-20"), false, &[0, 6], &none), 5.0);
        let hol: HashSet<_> = [d("2026-12-16")].into_iter().collect();
        assert_eq!(count_days(d("2026-12-14"), d("2026-12-20"), false, &[0, 6], &hol), 4.0);
        assert_eq!(count_days(d("2026-12-15"), d("2026-12-15"), true, &[0], &none), 0.5);
        assert_eq!(count_days(d("2026-12-20"), d("2026-12-20"), false, &[0], &none), 0.0);
    }
}
