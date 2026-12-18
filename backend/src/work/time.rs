//! Time tracking: one running timer per person, manual entries, and a
//! timesheet listing. People always see and edit their own entries;
//! `work.time.view` covers other people's by their placement.

use axum::{
    Json,
    extract::{Path, Query},
    http::StatusCode,
};
use chrono::{DateTime, Duration, NaiveDate, NaiveTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::tasks;
use crate::{
    auth::invalid,
    authz::catalog::{WORK_TASKS_VIEW, WORK_TIME_VIEW},
    company::{CompanyCtx, clean_optional, nullable, stale},
    error::{AppError, AppResult},
    http::client::ClientMeta,
};

/// Longest single entry.
const MAX_MINUTES: i32 = 24 * 60;
/// Most days one listing may span.
const MAX_RANGE_DAYS: i64 = 92;

#[derive(Debug, Clone, Serialize, ToSchema, sqlx::FromRow)]
pub struct TimeEntry {
    pub id: Uuid,
    pub task_id: Uuid,
    pub task_key: Option<String>,
    pub task_title: String,
    pub project_id: Option<Uuid>,
    pub project_name: Option<String>,
    pub project_color: Option<String>,
    pub user_id: Uuid,
    pub user_name: String,
    pub started_at: DateTime<Utc>,
    pub ended_at: Option<DateTime<Utc>>,
    /// Elapsed so far while running.
    pub minutes: i32,
    pub running: bool,
    pub note: Option<String>,
    pub version: i32,
    #[sqlx(skip)]
    pub can_edit: bool,
}

const SELECT: &str =
    "SELECT e.id, e.task_id, CASE WHEN p.id IS NOT NULL THEN p.code || '-' || t.number END AS task_key,
        t.title AS task_title, t.project_id, p.name AS project_name, p.color AS project_color, e.user_id,
        coalesce(u.display_name, u.full_name) AS user_name, e.started_at, e.ended_at,
        coalesce(e.minutes, (extract(epoch FROM now() - e.started_at) / 60)::int) AS minutes,
        e.ended_at IS NULL AS running, e.note, e.version
   FROM time_entries e
   JOIN tasks t ON t.id = e.task_id
   LEFT JOIN projects p ON p.id = t.project_id
   JOIN users u ON u.id = e.user_id";

fn mark(ctx: &CompanyCtx, mut e: TimeEntry) -> TimeEntry {
    e.can_edit = e.user_id == ctx.user.user_id;
    e
}

pub async fn running(ctx: &mut CompanyCtx) -> AppResult<Option<TimeEntry>> {
    let e: Option<TimeEntry> = sqlx::query_as(&format!("{SELECT} WHERE e.user_id = $1 AND e.ended_at IS NULL"))
        .bind(ctx.user.user_id)
        .fetch_optional(ctx.tx.conn())
        .await?;
    Ok(e.map(|e| mark(ctx, e)))
}

/// Entries on a task the caller can see: theirs plus those `work.time.view` covers.
pub async fn for_task(ctx: &mut CompanyCtx, task_id: Uuid) -> AppResult<Vec<TimeEntry>> {
    let filter = ctx.principal.decide(&WORK_TIME_VIEW).scope_filter(&ctx.principal);
    let rows: Vec<TimeEntry> = sqlx::query_as(&format!(
        "{SELECT} LEFT JOIN company_memberships m ON m.user_id = e.user_id
          WHERE e.task_id = $1 AND (e.user_id = $2 OR app_scope_permits($3, e.user_id, m.branch_id, m.department_id))
          ORDER BY e.started_at DESC LIMIT 100"
    ))
    .bind(task_id)
    .bind(ctx.user.user_id)
    .bind(&filter)
    .fetch_all(ctx.tx.conn())
    .await?;
    Ok(rows.into_iter().map(|e| mark(ctx, e)).collect())
}

/// Logging time needs edit access to the task.
async fn loggable_task(ctx: &mut CompanyCtx, task_id: Uuid) -> AppResult<()> {
    tasks::load_for_edit(ctx, task_id).await.map(|_| ())
}

async fn stop_running(ctx: &mut CompanyCtx) -> AppResult<Option<Uuid>> {
    Ok(sqlx::query_scalar(
        "UPDATE time_entries
            SET ended_at = least(now(), started_at + interval '24 hours'),
                minutes = least(1440, (extract(epoch FROM now() - started_at) / 60)::int)
          WHERE user_id = $1 AND ended_at IS NULL RETURNING id",
    )
    .bind(ctx.user.user_id)
    .fetch_optional(ctx.tx.conn())
    .await?)
}

#[utoipa::path(get, path = "/api/v1/timer", tag = "work", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 200, body = Option<TimeEntry>)))]
pub async fn current(mut ctx: CompanyCtx) -> AppResult<Json<Option<TimeEntry>>> {
    let e = running(&mut ctx).await?;
    ctx.commit().await?;
    Ok(Json(e))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct StartTimer {
    #[serde(default)]
    pub note: Option<String>,
}

/// Start the timer on a task; a timer running elsewhere is stopped first.
#[utoipa::path(post, path = "/api/v1/tasks/{id}/timer", tag = "work", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)), request_body = StartTimer,
    responses((status = 201, body = TimeEntry), (status = 403), (status = 404), (status = 422)))]
pub async fn start(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(task_id): Path<Uuid>,
    Json(req): Json<StartTimer>,
) -> AppResult<(StatusCode, Json<TimeEntry>)> {
    loggable_task(&mut ctx, task_id).await?;
    let note = clean_optional("note", req.note.as_deref().unwrap_or(""), 500)?;
    stop_running(&mut ctx).await?;
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO time_entries (company_id, task_id, user_id, started_at, note) VALUES ($1, $2, $3, now(), $4)
         RETURNING id",
    )
    .bind(ctx.company_id())
    .bind(task_id)
    .bind(ctx.user.user_id)
    .bind(&note)
    .fetch_one(ctx.tx.conn())
    .await?;
    // Starting work on a to-do moves it to in progress.
    sqlx::query(
        "UPDATE tasks SET status = 'in_progress',
                position = (SELECT coalesce(max(x.position), 0) + 1024 FROM tasks x WHERE x.status = 'in_progress'
                              AND x.project_id IS NOT DISTINCT FROM tasks.project_id AND x.deleted_at IS NULL)
          WHERE id = $1 AND status = 'todo'",
    )
    .bind(task_id)
    .execute(ctx.tx.conn())
    .await?;
    ctx.audit(&meta, "work.timer.started", "task", task_id, json!({ "entry_id": id })).await?;
    let e = load(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(e)))
}

#[utoipa::path(post, path = "/api/v1/timer/stop", tag = "work", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 200, body = TimeEntry), (status = 404)))]
pub async fn stop(mut ctx: CompanyCtx) -> AppResult<Json<TimeEntry>> {
    let id = stop_running(&mut ctx).await?.ok_or(AppError::NotFound)?;
    let e = load(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(e))
}

async fn load(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<TimeEntry> {
    let e: TimeEntry = sqlx::query_as(&format!("{SELECT} WHERE e.id = $1"))
        .bind(id)
        .fetch_optional(ctx.tx.conn())
        .await?
        .ok_or(AppError::NotFound)?;
    Ok(mark(ctx, e))
}

/// One of the caller's own entries.
async fn load_own(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<TimeEntry> {
    let e = load(ctx, id).await?;
    if e.user_id != ctx.user.user_id {
        return Err(AppError::NotFound);
    }
    Ok(e)
}

fn check_minutes(m: i32) -> AppResult<()> {
    if (1..=MAX_MINUTES).contains(&m) { Ok(()) } else { Err(invalid("minutes", "must be between 1 and 1440")) }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateTimeEntry {
    pub task_id: Uuid,
    /// The day worked (entries start at 09:00 UTC that day unless `started_at` is given).
    #[serde(default)]
    pub date: Option<NaiveDate>,
    #[serde(default)]
    pub started_at: Option<DateTime<Utc>>,
    pub minutes: i32,
    #[serde(default)]
    pub note: Option<String>,
}

#[utoipa::path(post, path = "/api/v1/time-entries", tag = "work", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")), request_body = CreateTimeEntry,
    responses((status = 201, body = TimeEntry), (status = 403), (status = 404), (status = 422)))]
pub async fn create(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Json(req): Json<CreateTimeEntry>,
) -> AppResult<(StatusCode, Json<TimeEntry>)> {
    loggable_task(&mut ctx, req.task_id).await?;
    check_minutes(req.minutes)?;
    let note = clean_optional("note", req.note.as_deref().unwrap_or(""), 500)?;
    // A date-only entry is judged by the company's calendar day, not by a
    // made-up clock time, so today's work can be logged at any hour.
    let (started, future) = match (req.started_at, req.date) {
        (Some(s), _) => (s, s + Duration::minutes(i64::from(req.minutes)) > Utc::now() + Duration::minutes(5)),
        (None, Some(d)) => (
            d.and_time(NaiveTime::from_hms_opt(9, 0, 0).unwrap_or_default()).and_utc(),
            d > crate::sales::today(&mut ctx).await?,
        ),
        (None, None) => return Err(invalid("date", "is required")),
    };
    let ended = started + Duration::minutes(i64::from(req.minutes));
    if future {
        return Err(invalid("date", "time cannot be logged in the future"));
    }
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO time_entries (company_id, task_id, user_id, started_at, ended_at, minutes, note)
         VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id",
    )
    .bind(ctx.company_id())
    .bind(req.task_id)
    .bind(ctx.user.user_id)
    .bind(started)
    .bind(ended)
    .bind(req.minutes)
    .bind(&note)
    .fetch_one(ctx.tx.conn())
    .await?;
    ctx.audit(&meta, "work.time.logged", "task", req.task_id, json!({ "entry_id": id, "minutes": req.minutes }))
        .await?;
    let e = load(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(e)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateTimeEntry {
    pub version: i32,
    /// Finished entries only.
    #[serde(default)]
    pub minutes: Option<i32>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<String>)]
    pub note: Option<Option<String>>,
}

#[utoipa::path(patch, path = "/api/v1/time-entries/{id}", tag = "work", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)), request_body = UpdateTimeEntry,
    responses((status = 200, body = TimeEntry), (status = 404), (status = 409), (status = 422)))]
pub async fn update(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<UpdateTimeEntry>,
) -> AppResult<Json<TimeEntry>> {
    let cur = load_own(&mut ctx, id).await?;
    if cur.version != req.version {
        return Err(stale());
    }
    let minutes = match req.minutes {
        Some(_) if cur.running => return Err(invalid("minutes", "stop the timer first")),
        Some(m) => {
            check_minutes(m)?;
            Some(m)
        }
        None => None,
    };
    let note = match &req.note {
        None => cur.note.clone(),
        Some(n) => clean_optional("note", n.as_deref().unwrap_or(""), 500)?,
    };
    let n = sqlx::query(
        "UPDATE time_entries SET note = $3,
                minutes = coalesce($4, minutes),
                ended_at = CASE WHEN $4::int IS NULL THEN ended_at ELSE started_at + make_interval(mins => $4) END
          WHERE id = $1 AND version = $2",
    )
    .bind(id)
    .bind(req.version)
    .bind(&note)
    .bind(minutes)
    .execute(ctx.tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(stale());
    }
    ctx.audit(&meta, "work.time.updated", "task", cur.task_id, json!({ "entry_id": id, "minutes": minutes })).await?;
    let e = load(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(e))
}

#[utoipa::path(delete, path = "/api/v1/time-entries/{id}", tag = "work", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    responses((status = 204), (status = 404)))]
pub async fn delete(mut ctx: CompanyCtx, meta: ClientMeta, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    let cur = load_own(&mut ctx, id).await?;
    sqlx::query("DELETE FROM time_entries WHERE id = $1").bind(id).execute(ctx.tx.conn()).await?;
    ctx.audit(&meta, "work.time.deleted", "task", cur.task_id, json!({ "entry_id": id, "minutes": cur.minutes }))
        .await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct TimeQuery {
    /// `me` (default), a user id, or `all` (everyone `work.time.view` covers).
    pub user: Option<String>,
    /// Defaults to this week (Monday–Sunday).
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
    pub project_id: Option<Uuid>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TimeSheet {
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub data: Vec<TimeEntry>,
    pub total_minutes: i64,
    /// Whether the caller may look at other people's time.
    pub can_view_others: bool,
}

#[utoipa::path(get, path = "/api/v1/time-entries", tag = "work", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), TimeQuery),
    responses((status = 200, body = TimeSheet), (status = 403), (status = 422)))]
pub async fn list(mut ctx: CompanyCtx, Query(q): Query<TimeQuery>) -> AppResult<Json<TimeSheet>> {
    ctx.principal.require(&WORK_TASKS_VIEW)?;
    let today = crate::sales::today(&mut ctx).await?;
    let (ws, we) = super::week_bounds(today);
    let from = q.from.unwrap_or(ws);
    let to = q.to.unwrap_or(if q.from.is_some() { from + Duration::days(6) } else { we });
    if to < from {
        return Err(invalid("to", "must not be before from"));
    }
    if (to - from).num_days() > MAX_RANGE_DAYS {
        return Err(invalid("to", "a timesheet can span at most 92 days"));
    }
    let decision = ctx.principal.decide(&WORK_TIME_VIEW);
    let can_view_others = decision.is_allowed();
    let filter = decision.scope_filter(&ctx.principal);
    let (user, everyone) = match q.user.as_deref() {
        None | Some("") | Some("me") => (Some(ctx.user.user_id), false),
        Some("all") => (None, true),
        Some(s) => (Some(Uuid::parse_str(s).map_err(|_| invalid("user", "must be me, all or a user id"))?), false),
    };
    let rows: Vec<TimeEntry> = sqlx::query_as(&format!(
        "{SELECT} LEFT JOIN company_memberships m ON m.user_id = e.user_id
          WHERE e.started_at >= $1::date AND e.started_at < $2::date + 1
            AND (e.user_id = $3 OR app_scope_permits($4, e.user_id, m.branch_id, m.department_id))
            AND ($5 OR e.user_id = $6)
            AND ($7::uuid IS NULL OR t.project_id = $7)
          ORDER BY e.started_at DESC
          LIMIT 2000"
    ))
    .bind(from)
    .bind(to)
    .bind(ctx.user.user_id)
    .bind(&filter)
    .bind(everyone)
    .bind(user)
    .bind(q.project_id)
    .fetch_all(ctx.tx.conn())
    .await?;
    let data: Vec<TimeEntry> = rows.into_iter().map(|e| mark(&ctx, e)).collect();
    let total_minutes = data.iter().map(|e| i64::from(e.minutes)).sum();
    ctx.commit().await?;
    Ok(Json(TimeSheet { from, to, data, total_minutes, can_view_others }))
}
