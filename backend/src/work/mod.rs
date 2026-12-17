//! Work management: projects (members, milestones), tasks (board, list,
//! calendar and timeline views, dependencies, checklists, comments,
//! recurrence) and time tracking.
//!
//! A task is visible to whoever the `work.tasks.view` scope covers (by its
//! assignee's placement), to its creator, and to every member of its
//! project, so a project team can work together whatever their role scope.

pub mod projects;
pub mod tasks;
pub mod time;

use axum::Json;
use chrono::{Datelike, Duration, Months, NaiveDate};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    auth::invalid,
    authz::{
        AccessDecision, RecordAttrs,
        catalog::{WORK_PROJECTS_VIEW, WORK_TASKS_VIEW},
    },
    company::CompanyCtx,
    error::{AppError, AppResult},
};

/// SQL predicate: the task `t` is visible. `$a` is the scope filter of
/// `work.tasks.view`, `$b` the caller's user id.
pub fn task_visible(a: usize, b: usize) -> String {
    format!(
        "(app_scope_permits(${a}, t.assignee_user_id, t.branch_id, t.department_id) OR t.created_by = ${b}
          OR (t.project_id IS NOT NULL AND EXISTS (SELECT 1 FROM project_members pm
                WHERE pm.project_id = t.project_id AND pm.user_id = ${b})))"
    )
}

/// SQL predicate: the project `p` is visible (`$a` = scope filter of
/// `work.projects.view`, `$b` = caller).
pub fn project_visible(a: usize, b: usize) -> String {
    format!(
        "(app_scope_permits(${a}, p.owner_user_id, p.branch_id, p.department_id)
          OR EXISTS (SELECT 1 FROM project_members pm WHERE pm.project_id = p.id AND pm.user_id = ${b}))"
    )
}

pub async fn is_member(ctx: &mut CompanyCtx, project_id: Uuid, user_id: Uuid) -> AppResult<bool> {
    Ok(sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM project_members WHERE project_id = $1 AND user_id = $2)")
        .bind(project_id)
        .bind(user_id)
        .fetch_one(ctx.tx.conn())
        .await?)
}

/// A permission decision on a record: allowed by scope, or allowed at all
/// for someone who is part of the work (project member or creator).
pub fn permits_or_involved(decision: &AccessDecision, ctx: &CompanyCtx, attrs: &RecordAttrs, involved: bool) -> bool {
    decision.permits(&ctx.principal, attrs) || (involved && decision.is_allowed())
}

/// Ownership attributes and membership of a live project.
pub async fn project_access(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<(RecordAttrs, bool)> {
    let row: Option<(Option<Uuid>, Option<Uuid>, Option<Uuid>)> = sqlx::query_as(
        "SELECT owner_user_id, branch_id, department_id FROM projects WHERE id = $1 AND deleted_at IS NULL",
    )
    .bind(id)
    .fetch_optional(ctx.tx.conn())
    .await?;
    let (o, b, d) = row.ok_or(AppError::NotFound)?;
    let me = ctx.user.user_id;
    let member = is_member(ctx, id, me).await?;
    Ok((RecordAttrs { owner_user_id: o, branch_id: b, department_id: d }, member))
}

/// Fail with 404 unless the caller may see the project.
pub async fn require_project_visible(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<(RecordAttrs, bool)> {
    let (attrs, member) = project_access(ctx, id).await?;
    let d = ctx.principal.decide(&WORK_PROJECTS_VIEW);
    if !(member || d.permits(&ctx.principal, &attrs)) {
        return Err(AppError::NotFound);
    }
    Ok((attrs, member))
}

/// How a task repeats once it is done.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Recurrence {
    /// `daily`, `weekly` or `monthly`.
    pub freq: String,
    /// Every `interval` days / weeks / months (1–365).
    #[serde(default = "one")]
    pub interval: u32,
    /// No occurrence is due after this date.
    #[serde(default)]
    pub until: Option<NaiveDate>,
}

fn one() -> u32 {
    1
}

impl Recurrence {
    pub fn validate(&self) -> AppResult<()> {
        if !["daily", "weekly", "monthly"].contains(&self.freq.as_str()) {
            return Err(invalid("recurrence", "freq must be daily, weekly or monthly"));
        }
        if !(1..=365).contains(&self.interval) {
            return Err(invalid("recurrence", "interval must be between 1 and 365"));
        }
        Ok(())
    }

    /// The due date after `due`, or `None` when the series has ended.
    pub fn next(&self, due: NaiveDate) -> Option<NaiveDate> {
        let n = match self.freq.as_str() {
            "daily" => due.checked_add_signed(Duration::days(i64::from(self.interval)))?,
            "weekly" => due.checked_add_signed(Duration::weeks(i64::from(self.interval)))?,
            // Day clamps to the month's end (31 Jan → 28/29 Feb).
            "monthly" => due.checked_add_months(Months::new(self.interval))?,
            _ => return None,
        };
        match self.until {
            Some(u) if n > u => None,
            _ => Some(n),
        }
    }

    pub fn from_value(v: &Value) -> Option<Self> {
        serde_json::from_value(v.clone()).ok()
    }
}

/// Monday to Sunday of the week containing `d`.
pub fn week_bounds(d: NaiveDate) -> (NaiveDate, NaiveDate) {
    let start = d - Duration::days(i64::from(d.weekday().num_days_from_monday()));
    (start, start + Duration::days(6))
}

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct UpcomingTask {
    pub id: Uuid,
    pub key: Option<String>,
    pub title: String,
    pub status: String,
    pub priority: String,
    pub due_date: Option<NaiveDate>,
    pub project_name: Option<String>,
    pub project_color: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct WorkSummary {
    pub today: NaiveDate,
    pub open_count: i64,
    pub overdue_count: i64,
    pub due_today: i64,
    pub due_this_week: i64,
    pub done_this_week: i64,
    pub logged_minutes_this_week: i64,
    pub active_projects: i64,
    /// My open tasks that are overdue or due in the next 7 days.
    pub upcoming: Vec<UpcomingTask>,
    pub running_timer: Option<time::TimeEntry>,
}

/// The caller's own workload: what is due, what is late, time this week.
#[utoipa::path(get, path = "/api/v1/work/summary", tag = "work", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 200, body = WorkSummary), (status = 403)))]
pub async fn summary(mut ctx: CompanyCtx) -> AppResult<Json<WorkSummary>> {
    ctx.principal.require(&WORK_TASKS_VIEW)?;
    let today = crate::sales::today(&mut ctx).await?;
    let (ws, we) = week_bounds(today);
    let me = ctx.user.user_id;
    let (open_count, overdue_count, due_today, due_this_week, done_this_week): (i64, i64, i64, i64, i64) =
        sqlx::query_as(
            "SELECT count(*) FILTER (WHERE status <> 'done'),
                    count(*) FILTER (WHERE status <> 'done' AND due_date < $2),
                    count(*) FILTER (WHERE status <> 'done' AND due_date = $2),
                    count(*) FILTER (WHERE status <> 'done' AND due_date BETWEEN $3 AND $4),
                    count(*) FILTER (WHERE status = 'done' AND completed_at::date BETWEEN $3 AND $4)
               FROM tasks WHERE assignee_user_id = $1 AND deleted_at IS NULL",
        )
        .bind(me)
        .bind(today)
        .bind(ws)
        .bind(we)
        .fetch_one(ctx.tx.conn())
        .await?;
    let logged: i64 = sqlx::query_scalar(
        "SELECT coalesce(sum(coalesce(minutes, extract(epoch FROM now() - started_at)::int / 60)), 0)::bigint
           FROM time_entries WHERE user_id = $1 AND started_at::date BETWEEN $2 AND $3",
    )
    .bind(me)
    .bind(ws)
    .bind(we)
    .fetch_one(ctx.tx.conn())
    .await?;
    let filter = ctx.principal.decide(&WORK_PROJECTS_VIEW).scope_filter(&ctx.principal);
    let active_projects: i64 = sqlx::query_scalar(&format!(
        "SELECT count(*) FROM projects p WHERE p.deleted_at IS NULL AND p.status = 'active' AND {}",
        project_visible(1, 2)
    ))
    .bind(&filter)
    .bind(me)
    .fetch_one(ctx.tx.conn())
    .await?;
    let upcoming: Vec<UpcomingTask> = sqlx::query_as(
        "SELECT t.id, CASE WHEN p.id IS NOT NULL THEN p.code || '-' || t.number END AS key, t.title, t.status,
                t.priority, t.due_date, p.name AS project_name, p.color AS project_color
           FROM tasks t LEFT JOIN projects p ON p.id = t.project_id
          WHERE t.assignee_user_id = $1 AND t.deleted_at IS NULL AND t.status <> 'done'
            AND t.due_date IS NOT NULL AND t.due_date <= $2 + 7
          ORDER BY t.due_date,
                   array_position(ARRAY['urgent','high','medium','low'], t.priority), t.created_at
          LIMIT 20",
    )
    .bind(me)
    .bind(today)
    .fetch_all(ctx.tx.conn())
    .await?;
    let running_timer = time::running(&mut ctx).await?;
    ctx.commit().await?;
    Ok(Json(WorkSummary {
        today,
        open_count,
        overdue_count,
        due_today,
        due_this_week,
        done_this_week,
        logged_minutes_this_week: logged,
        active_projects,
        upcoming,
        running_timer,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn recurrence_advances_and_stops() {
        let r = Recurrence { freq: "weekly".into(), interval: 2, until: Some(d("2027-01-20")) };
        assert_eq!(r.next(d("2026-12-30")), Some(d("2027-01-13")));
        assert_eq!(r.next(d("2027-01-13")), None);
        let m = Recurrence { freq: "monthly".into(), interval: 1, until: None };
        assert_eq!(m.next(d("2027-01-31")), Some(d("2027-02-28")));
        let x = Recurrence { freq: "hourly".into(), interval: 1, until: None };
        assert!(x.validate().is_err());
        assert!(Recurrence { freq: "daily".into(), interval: 0, until: None }.validate().is_err());
    }

    #[test]
    fn weeks_start_on_monday() {
        assert_eq!(week_bounds(d("2026-12-17")), (d("2026-12-14"), d("2026-12-20")));
        assert_eq!(week_bounds(d("2026-12-14")), (d("2026-12-14"), d("2026-12-20")));
    }
}
