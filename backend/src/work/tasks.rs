//! Tasks: list, board, calendar, detail, board moves (fractional positions
//! like the sales board), dependencies with cycle checks, checklists,
//! comments and recurrence.

use std::collections::{HashMap, HashSet};

use axum::{
    Json,
    extract::{Path, Query},
    http::StatusCode,
};
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::custom::{entity, records::RefLabel};

use super::{Recurrence, permits_or_involved, projects, require_project_visible, task_visible};
use crate::{
    auth::invalid,
    authz::{
        RecordAttrs,
        catalog::{WORK_TASKS_ASSIGN, WORK_TASKS_CREATE, WORK_TASKS_DELETE, WORK_TASKS_EDIT, WORK_TASKS_VIEW},
    },
    automation,
    company::{CompanyCtx, clean_optional, clean_required, diff, nullable, stale},
    crm::{like_pattern, owner_placement},
    error::{AppError, AppResult},
    http::client::ClientMeta,
    sales::opportunities::between,
};

pub const STATUSES: [&str; 4] = ["todo", "in_progress", "review", "done"];
pub const PRIORITIES: [&str; 4] = ["low", "medium", "high", "urgent"];
const STEP: f64 = 1024.0;
const COLUMN_LIMIT: i64 = 200;
/// The done column shows tasks finished within this many days.
const DONE_WINDOW_DAYS: i32 = 14;
const MAX_CHECKLIST: i64 = 100;
const MAX_DEPENDENCIES: i64 = 50;

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct Task {
    pub id: Uuid,
    pub project_id: Option<Uuid>,
    pub project_name: Option<String>,
    pub project_color: Option<String>,
    pub number: Option<i32>,
    /// `CODE-number`, e.g. `WEB-12`; personal tasks have none.
    pub key: Option<String>,
    pub milestone_id: Option<Uuid>,
    pub milestone_name: Option<String>,
    pub title: String,
    pub description: Option<String>,
    /// `todo`, `in_progress`, `review` or `done`.
    pub status: String,
    /// `low`, `medium`, `high` or `urgent`.
    pub priority: String,
    pub start_date: Option<NaiveDate>,
    pub due_date: Option<NaiveDate>,
    pub estimate_minutes: Option<i32>,
    pub logged_minutes: i64,
    pub position: f64,
    pub completed_at: Option<DateTime<Utc>>,
    #[schema(value_type = Option<Recurrence>)]
    pub recurrence: Option<Value>,
    pub recurrence_parent_id: Option<Uuid>,
    pub assignee_user_id: Option<Uuid>,
    pub assignee_name: Option<String>,
    pub branch_id: Option<Uuid>,
    pub department_id: Option<Uuid>,
    pub created_by: Option<Uuid>,
    pub created_by_name: Option<String>,
    pub checklist_total: i64,
    pub checklist_done: i64,
    pub comment_count: i64,
    /// Waiting on a dependency that is not done.
    pub blocked: bool,
    /// Values of the company's custom fields, by field key.
    #[schema(value_type = Object)]
    pub custom_data: Value,
    /// Labels of the users, customers and records custom values link to
    /// (single-record responses only).
    #[sqlx(skip)]
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    pub custom_refs: HashMap<Uuid, RefLabel>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub version: i32,
    #[sqlx(skip)]
    pub can_edit: bool,
    #[sqlx(skip)]
    pub can_assign: bool,
    #[sqlx(skip)]
    pub can_delete: bool,
}

const SELECT: &str = "SELECT t.id, t.project_id, p.name AS project_name, p.color AS project_color, t.number,
        CASE WHEN p.id IS NOT NULL THEN p.code || '-' || t.number END AS key,
        t.milestone_id, ms.name AS milestone_name, t.title, t.description, t.status, t.priority, t.start_date,
        t.due_date, t.estimate_minutes,
        (SELECT coalesce(sum(coalesce(e.minutes, extract(epoch FROM now() - e.started_at)::int / 60)), 0)::bigint
           FROM time_entries e WHERE e.task_id = t.id) AS logged_minutes,
        t.position, t.completed_at, t.recurrence, t.recurrence_parent_id, t.assignee_user_id,
        coalesce(a.display_name, a.full_name) AS assignee_name, t.branch_id, t.department_id, t.created_by,
        coalesce(cb.display_name, cb.full_name) AS created_by_name,
        (SELECT count(*) FROM task_checklist_items ci WHERE ci.task_id = t.id) AS checklist_total,
        (SELECT count(*) FROM task_checklist_items ci WHERE ci.task_id = t.id AND ci.done) AS checklist_done,
        (SELECT count(*) FROM task_comments tc WHERE tc.task_id = t.id) AS comment_count,
        EXISTS (SELECT 1 FROM task_dependencies d JOIN tasks dt ON dt.id = d.depends_on_id
                 WHERE d.task_id = t.id AND dt.status <> 'done' AND dt.deleted_at IS NULL) AS blocked,
        t.custom_data, t.created_at, t.updated_at, t.version
   FROM tasks t
   LEFT JOIN projects p ON p.id = t.project_id
   LEFT JOIN milestones ms ON ms.id = t.milestone_id
   LEFT JOIN users a ON a.id = t.assignee_user_id
   LEFT JOIN users cb ON cb.id = t.created_by";

pub fn attrs(t: &Task) -> RecordAttrs {
    RecordAttrs { owner_user_id: t.assignee_user_id, branch_id: t.branch_id, department_id: t.department_id }
}

/// Projects the caller is a member of.
pub async fn my_projects(ctx: &mut CompanyCtx) -> AppResult<HashSet<Uuid>> {
    let ids: Vec<Uuid> = sqlx::query_scalar("SELECT project_id FROM project_members WHERE user_id = $1")
        .bind(ctx.user.user_id)
        .fetch_all(ctx.tx.conn())
        .await?;
    Ok(ids.into_iter().collect())
}

fn involved(ctx: &CompanyCtx, t: &Task, mine: &HashSet<Uuid>) -> bool {
    t.created_by == Some(ctx.user.user_id) || t.project_id.is_some_and(|p| mine.contains(&p))
}

fn annotate(ctx: &CompanyCtx, t: &mut Task, mine: &HashSet<Uuid>) {
    let a = attrs(t);
    let inv = involved(ctx, t, mine);
    t.can_edit = permits_or_involved(&ctx.principal.decide(&WORK_TASKS_EDIT), ctx, &a, inv);
    t.can_assign = permits_or_involved(&ctx.principal.decide(&WORK_TASKS_ASSIGN), ctx, &a, inv);
    // Deleting needs real scope, or having created the task.
    t.can_delete =
        permits_or_involved(&ctx.principal.decide(&WORK_TASKS_DELETE), ctx, &a, t.created_by == Some(ctx.user.user_id));
}

fn visible(ctx: &CompanyCtx, t: &Task, mine: &HashSet<Uuid>) -> bool {
    involved(ctx, t, mine) || ctx.principal.decide(&WORK_TASKS_VIEW).permits(&ctx.principal, &attrs(t))
}

/// A live task the caller may see (404 otherwise), annotated.
pub async fn load(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<Task> {
    let mut t: Task = sqlx::query_as(&format!("{SELECT} WHERE t.id = $1 AND t.deleted_at IS NULL"))
        .bind(id)
        .fetch_optional(ctx.tx.conn())
        .await?
        .ok_or(AppError::NotFound)?;
    let mine = my_projects(ctx).await?;
    if !visible(ctx, &t, &mine) {
        return Err(AppError::NotFound);
    }
    annotate(ctx, &mut t, &mine);
    t.custom_refs = entity::refs(ctx, "task", &t.custom_data).await?;
    Ok(t)
}

fn forbid(what: &str) -> AppError {
    AppError::Forbidden(format!("you cannot {what} this task"))
}

/// A live task the caller may edit.
pub async fn load_for_edit(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<Task> {
    let t = load(ctx, id).await?;
    if !t.can_edit {
        return Err(forbid("edit"));
    }
    Ok(t)
}

fn parse_assignee(ctx: &CompanyCtx, raw: Option<&str>) -> AppResult<(Option<Uuid>, bool)> {
    Ok(match raw {
        None | Some("") => (None, false),
        Some("me") => (Some(ctx.user.user_id), false),
        Some("unassigned") => (None, true),
        Some(s) => {
            (Some(Uuid::parse_str(s).map_err(|_| invalid("assignee", "must be a user id, me or unassigned"))?), false)
        }
    })
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct TaskQuery {
    /// Title, description or key contains this text.
    pub q: Option<String>,
    pub project_id: Option<Uuid>,
    pub milestone_id: Option<Uuid>,
    /// A user id, `me` or `unassigned`.
    pub assignee: Option<String>,
    /// `open` (default: not done), `all`, or one status.
    pub status: Option<String>,
    pub priority: Option<String>,
    /// `overdue`, `today` or `week` (relative to the company's date).
    pub due: Option<String>,
    /// Due on or after / before (inclusive), for calendars.
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
    /// `due` (default), `priority`, `recent` or `title`.
    pub sort: Option<String>,
    /// Conditions on custom fields as a JSON list, e.g.
    /// `[{"field":"region","op":"eq","value":"west"}]`.
    pub custom: Option<String>,
    pub page: Option<i64>,
    /// Up to 200.
    pub per_page: Option<i64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TaskPage {
    pub data: Vec<Task>,
    pub total: i64,
    pub page: i64,
    pub per_page: i64,
}

#[utoipa::path(get, path = "/api/v1/tasks", tag = "work", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), TaskQuery),
    responses((status = 200, body = TaskPage), (status = 403), (status = 404), (status = 422)))]
pub async fn list(mut ctx: CompanyCtx, Query(q): Query<TaskQuery>) -> AppResult<Json<TaskPage>> {
    ctx.principal.require(&WORK_TASKS_VIEW)?;
    if let Some(p) = q.project_id {
        require_project_visible(&mut ctx, p).await?;
    }
    let filter = ctx.principal.decide(&WORK_TASKS_VIEW).scope_filter(&ctx.principal);
    let status = q.status.as_deref().unwrap_or("open");
    if status != "open" && status != "all" && !STATUSES.contains(&status) {
        return Err(invalid("status", "must be open, all or a task status"));
    }
    if let Some(p) = q.priority.as_deref()
        && !PRIORITIES.contains(&p)
    {
        return Err(invalid("priority", "unknown priority"));
    }
    let due = q.due.as_deref().unwrap_or("");
    if !["", "overdue", "today", "week"].contains(&due) {
        return Err(invalid("due", "must be overdue, today or week"));
    }
    let today = crate::sales::today(&mut ctx).await?;
    let (_, week_end) = super::week_bounds(today);
    let (assignee, unassigned) = parse_assignee(&ctx, q.assignee.as_deref())?;
    let order = match q.sort.as_deref().unwrap_or("due") {
        "due" => {
            "t.due_date NULLS LAST, array_position(ARRAY['urgent','high','medium','low'], t.priority), t.created_at"
        }
        "priority" => {
            "array_position(ARRAY['urgent','high','medium','low'], t.priority), t.due_date NULLS LAST, t.created_at"
        }
        "recent" => "t.created_at DESC",
        "title" => "lower(t.title), t.created_at",
        _ => return Err(invalid("sort", "must be due, priority, recent or title")),
    };
    let page = q.page.unwrap_or(1).max(1);
    let per_page = q.per_page.unwrap_or(50).clamp(1, 200);
    let pattern = like_pattern(q.q.as_deref());
    let wh = format!(
        "t.deleted_at IS NULL AND {}
          AND ($3::text IS NULL OR t.title ILIKE $3 OR t.description ILIKE $3 OR (p.code || '-' || t.number) ILIKE $3)
          AND ($4::uuid IS NULL OR t.project_id = $4)
          AND ($5::uuid IS NULL OR t.assignee_user_id = $5)
          AND (NOT $6 OR t.assignee_user_id IS NULL)
          AND ($7 = 'all' OR ($7 = 'open' AND t.status <> 'done') OR t.status = $7)
          AND ($8::text IS NULL OR t.priority = $8)
          AND ($9 = '' OR ($9 = 'overdue' AND t.status <> 'done' AND t.due_date < $10)
               OR ($9 = 'today' AND t.due_date = $10) OR ($9 = 'week' AND t.due_date BETWEEN $10 AND $11))
          AND ($12::date IS NULL OR t.due_date >= $12)
          AND ($13::date IS NULL OR t.due_date <= $13)
          AND ($14::uuid IS NULL OR t.milestone_id = $14)
          AND ($15::uuid[] IS NULL OR t.id = ANY($15))",
        task_visible(1, 2)
    );
    let custom_ids = entity::filter_ids(&mut ctx, "task", q.custom.as_deref()).await?;
    macro_rules! binds {
        ($q:expr) => {
            $q.bind(&filter)
                .bind(ctx.user.user_id)
                .bind(&pattern)
                .bind(q.project_id)
                .bind(assignee)
                .bind(unassigned)
                .bind(status)
                .bind(q.priority.as_deref())
                .bind(due)
                .bind(today)
                .bind(week_end)
                .bind(q.from)
                .bind(q.to)
                .bind(q.milestone_id)
                .bind(&custom_ids)
        };
    }
    let total: i64 = binds!(sqlx::query_scalar(&format!(
        "SELECT count(*) FROM tasks t LEFT JOIN projects p ON p.id = t.project_id WHERE {wh}"
    )))
    .fetch_one(ctx.tx.conn())
    .await?;
    let mut rows: Vec<Task> =
        binds!(sqlx::query_as(&format!("{SELECT} WHERE {wh} ORDER BY {order} LIMIT $16 OFFSET $17")))
            .bind(per_page)
            .bind((page - 1) * per_page)
            .fetch_all(ctx.tx.conn())
            .await?;
    let mine = my_projects(&mut ctx).await?;
    for t in &mut rows {
        annotate(&ctx, t, &mine);
    }
    ctx.commit().await?;
    Ok(Json(TaskPage { data: rows, total, page, per_page }))
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct BoardQuery {
    /// One project's board; without it, the tasks the filters match across projects.
    pub project_id: Option<Uuid>,
    /// A user id, `me` or `unassigned`.
    pub assignee: Option<String>,
    pub q: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TaskColumn {
    pub status: String,
    pub count: i64,
    pub items: Vec<Task>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TaskBoard {
    pub columns: Vec<TaskColumn>,
    pub can_create: bool,
}

/// Kanban board: one column per status; done shows the last 14 days.
#[utoipa::path(get, path = "/api/v1/tasks/board", tag = "work", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), BoardQuery),
    responses((status = 200, body = TaskBoard), (status = 403), (status = 404), (status = 422)))]
pub async fn board(mut ctx: CompanyCtx, Query(q): Query<BoardQuery>) -> AppResult<Json<TaskBoard>> {
    ctx.principal.require(&WORK_TASKS_VIEW)?;
    let mut can_create = ctx.principal.decide(&WORK_TASKS_CREATE).is_allowed();
    if let Some(p) = q.project_id {
        require_project_visible(&mut ctx, p).await?;
        can_create = projects::load(&mut ctx, p).await?.can_create_tasks;
    }
    let filter = ctx.principal.decide(&WORK_TASKS_VIEW).scope_filter(&ctx.principal);
    let (assignee, unassigned) = parse_assignee(&ctx, q.assignee.as_deref())?;
    let pattern = like_pattern(q.q.as_deref());
    let wh = format!(
        "t.deleted_at IS NULL AND {}
          AND ($3::uuid IS NULL OR t.project_id = $3)
          AND ($4::uuid IS NULL OR t.assignee_user_id = $4)
          AND (NOT $5 OR t.assignee_user_id IS NULL)
          AND ($6::text IS NULL OR t.title ILIKE $6 OR (p.code || '-' || t.number) ILIKE $6)
          AND (t.status <> 'done' OR t.completed_at > now() - make_interval(days => $7))",
        task_visible(1, 2)
    );
    let counts: Vec<(String, i64)> = sqlx::query_as(&format!(
        "SELECT t.status, count(*) FROM tasks t LEFT JOIN projects p ON p.id = t.project_id WHERE {wh} GROUP BY t.status"
    ))
    .bind(&filter)
    .bind(ctx.user.user_id)
    .bind(q.project_id)
    .bind(assignee)
    .bind(unassigned)
    .bind(&pattern)
    .bind(DONE_WINDOW_DAYS)
    .fetch_all(ctx.tx.conn())
    .await?;
    let items: Vec<Task> = sqlx::query_as(&format!(
        "SELECT * FROM (
            SELECT x.*, row_number() OVER (PARTITION BY x.status ORDER BY x.position, x.created_at) AS rn
              FROM ({SELECT} WHERE {wh}) x
         ) y WHERE rn <= $8 ORDER BY position, created_at"
    ))
    .bind(&filter)
    .bind(ctx.user.user_id)
    .bind(q.project_id)
    .bind(assignee)
    .bind(unassigned)
    .bind(&pattern)
    .bind(DONE_WINDOW_DAYS)
    .bind(COLUMN_LIMIT)
    .fetch_all(ctx.tx.conn())
    .await?;
    let mine = my_projects(&mut ctx).await?;
    let mut columns: Vec<TaskColumn> = STATUSES
        .iter()
        .map(|s| TaskColumn {
            status: (*s).to_owned(),
            count: counts.iter().find(|c| c.0 == *s).map_or(0, |c| c.1),
            items: vec![],
        })
        .collect();
    for mut t in items {
        annotate(&ctx, &mut t, &mine);
        if let Some(c) = columns.iter_mut().find(|c| c.status == t.status) {
            c.items.push(t);
        }
    }
    ctx.commit().await?;
    Ok(Json(TaskBoard { columns, can_create }))
}

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct TaskLink {
    pub id: Uuid,
    pub key: Option<String>,
    pub title: String,
    pub status: String,
}

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct ChecklistItem {
    pub id: Uuid,
    pub body: String,
    pub done: bool,
    pub sort_order: i32,
}

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct Comment {
    pub id: Uuid,
    pub author_user_id: Uuid,
    pub author_name: String,
    pub body: String,
    pub created_at: DateTime<Utc>,
    pub edited_at: Option<DateTime<Utc>>,
    #[sqlx(skip)]
    pub can_delete: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TaskDetail {
    #[serde(flatten)]
    pub task: Task,
    /// Tasks this one waits for.
    pub depends_on: Vec<TaskLink>,
    /// Tasks waiting for this one.
    pub blocking: Vec<TaskLink>,
    pub checklist: Vec<ChecklistItem>,
    pub comments: Vec<Comment>,
    pub time_entries: Vec<super::time::TimeEntry>,
}

const LINK_SELECT: &str = "SELECT x.id, CASE WHEN p.id IS NOT NULL THEN p.code || '-' || x.number END AS key,
        x.title, x.status FROM tasks x LEFT JOIN projects p ON p.id = x.project_id";

pub async fn detail(ctx: &mut CompanyCtx, task: Task) -> AppResult<TaskDetail> {
    let id = task.id;
    let depends_on = sqlx::query_as(&format!(
        "{LINK_SELECT} JOIN task_dependencies d ON d.depends_on_id = x.id
          WHERE d.task_id = $1 AND x.deleted_at IS NULL ORDER BY x.due_date NULLS LAST, x.created_at"
    ))
    .bind(id)
    .fetch_all(ctx.tx.conn())
    .await?;
    let blocking = sqlx::query_as(&format!(
        "{LINK_SELECT} JOIN task_dependencies d ON d.task_id = x.id
          WHERE d.depends_on_id = $1 AND x.deleted_at IS NULL ORDER BY x.due_date NULLS LAST, x.created_at"
    ))
    .bind(id)
    .fetch_all(ctx.tx.conn())
    .await?;
    let checklist = checklist(ctx, id).await?;
    let mut comments: Vec<Comment> = sqlx::query_as(
        "SELECT c.id, c.author_user_id, coalesce(u.display_name, u.full_name) AS author_name, c.body, c.created_at,
                c.edited_at
           FROM task_comments c JOIN users u ON u.id = c.author_user_id
          WHERE c.task_id = $1 ORDER BY c.created_at",
    )
    .bind(id)
    .fetch_all(ctx.tx.conn())
    .await?;
    for c in &mut comments {
        c.can_delete = c.author_user_id == ctx.user.user_id || task.can_delete;
    }
    let time_entries = super::time::for_task(ctx, id).await?;
    Ok(TaskDetail { task, depends_on, blocking, checklist, comments, time_entries })
}

async fn checklist(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<Vec<ChecklistItem>> {
    Ok(sqlx::query_as(
        "SELECT id, body, done, sort_order FROM task_checklist_items WHERE task_id = $1 ORDER BY sort_order, created_at",
    )
    .bind(id)
    .fetch_all(ctx.tx.conn())
    .await?)
}

#[utoipa::path(get, path = "/api/v1/tasks/{id}", tag = "work", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    responses((status = 200, body = TaskDetail), (status = 404)))]
pub async fn get(mut ctx: CompanyCtx, Path(id): Path<Uuid>) -> AppResult<Json<TaskDetail>> {
    ctx.principal.require(&WORK_TASKS_VIEW)?;
    let t = load(&mut ctx, id).await?;
    let d = detail(&mut ctx, t).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

fn check_dates(start: Option<NaiveDate>, due: Option<NaiveDate>) -> AppResult<()> {
    if let (Some(s), Some(d)) = (start, due)
        && d < s
    {
        return Err(invalid("due_date", "must not be before the start date"));
    }
    Ok(())
}

fn clean_recurrence(r: Option<&Recurrence>, due: Option<NaiveDate>) -> AppResult<Option<Value>> {
    match r {
        None => Ok(None),
        Some(r) => {
            r.validate()?;
            if due.is_none() {
                return Err(invalid("recurrence", "a repeating task needs a due date"));
            }
            Ok(Some(json!(r)))
        }
    }
}

fn check_priority(p: &str) -> AppResult<()> {
    if PRIORITIES.contains(&p) { Ok(()) } else { Err(invalid("priority", "must be low, medium, high or urgent")) }
}

fn check_estimate(e: Option<i32>) -> AppResult<()> {
    match e {
        Some(m) if !(1..=100_000).contains(&m) => Err(invalid("estimate_minutes", "must be between 1 and 100000")),
        _ => Ok(()),
    }
}

async fn check_milestone(ctx: &mut CompanyCtx, project_id: Option<Uuid>, milestone_id: Option<Uuid>) -> AppResult<()> {
    if let Some(m) = milestone_id {
        let ok: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM milestones WHERE id = $1 AND project_id = $2)")
            .bind(m)
            .bind(project_id)
            .fetch_one(ctx.tx.conn())
            .await?;
        if !ok {
            return Err(invalid("milestone_id", "must be a milestone of the task's project"));
        }
    }
    Ok(())
}

/// Assigning someone else needs `work.tasks.assign` over the new assignee
/// (or project membership with the permission at any scope). Project tasks
/// pull the assignee into the project.
async fn placement_for(
    ctx: &mut CompanyCtx,
    project_id: Option<Uuid>,
    assignee: Option<Uuid>,
    member: bool,
) -> AppResult<(Option<Uuid>, Option<Uuid>)> {
    let (branch_id, department_id) = match assignee {
        Some(u) => owner_placement(ctx, "assignee_user_id", u).await?,
        None => (ctx.principal.branch_id, ctx.principal.department_id),
    };
    if assignee != Some(ctx.user.user_id) {
        let target = RecordAttrs { owner_user_id: assignee, branch_id, department_id };
        if !permits_or_involved(&ctx.principal.decide(&WORK_TASKS_ASSIGN), ctx, &target, member) {
            return Err(AppError::Forbidden("you cannot assign tasks to this person".into()));
        }
    }
    if let (Some(p), Some(u)) = (project_id, assignee) {
        projects::add_member(ctx, p, u, "assignee_user_id").await?;
    }
    Ok((branch_id, department_id))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateTask {
    pub title: String,
    #[serde(default)]
    pub project_id: Option<Uuid>,
    #[serde(default)]
    pub milestone_id: Option<Uuid>,
    #[serde(default)]
    pub description: Option<String>,
    /// Default `todo`; a new task cannot start as done.
    #[serde(default)]
    pub status: Option<String>,
    /// Default `medium`.
    #[serde(default)]
    pub priority: Option<String>,
    #[serde(default)]
    pub start_date: Option<NaiveDate>,
    #[serde(default)]
    pub due_date: Option<NaiveDate>,
    #[serde(default)]
    pub estimate_minutes: Option<i32>,
    #[serde(default)]
    pub recurrence: Option<Recurrence>,
    /// Defaults to the caller; `null` explicitly leaves it unassigned.
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<Uuid>)]
    pub assignee_user_id: Option<Option<Uuid>>,
    /// Custom field values by key (`null` clears one). On create, required
    /// custom fields must be given.
    #[serde(default)]
    #[schema(value_type = Option<Object>)]
    pub custom: Option<Map<String, Value>>,
}

#[utoipa::path(post, path = "/api/v1/tasks", tag = "work", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")), request_body = CreateTask,
    responses((status = 201, body = TaskDetail), (status = 403), (status = 404), (status = 422)))]
pub async fn create(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Json(req): Json<CreateTask>,
) -> AppResult<(StatusCode, Json<TaskDetail>)> {
    ctx.principal.require(&WORK_TASKS_CREATE)?;
    let title = clean_required("title", &req.title, 200)?;
    let description = clean_optional("description", req.description.as_deref().unwrap_or(""), 8000)?;
    let status = req.status.as_deref().unwrap_or("todo");
    if !STATUSES.contains(&status) || status == "done" {
        return Err(invalid("status", "must be todo, in_progress or review"));
    }
    let priority = req.priority.as_deref().unwrap_or("medium");
    check_priority(priority)?;
    check_dates(req.start_date, req.due_date)?;
    check_estimate(req.estimate_minutes)?;
    let recurrence = clean_recurrence(req.recurrence.as_ref(), req.due_date)?;
    let mut member = false;
    let mut number: Option<i32> = None;
    if let Some(p) = req.project_id {
        let project = projects::load(&mut ctx, p).await?;
        if !(project.is_member
            || ctx
                .principal
                .decide(&crate::authz::catalog::WORK_PROJECTS_VIEW)
                .permits(&ctx.principal, &projects::attrs(&project)))
        {
            return Err(AppError::NotFound);
        }
        if !project.can_create_tasks {
            return Err(AppError::Forbidden("you cannot add tasks to this project".into()));
        }
        if matches!(project.status.as_str(), "completed" | "cancelled") {
            return Err(invalid("project_id", "the project is closed"));
        }
        member = project.is_member;
        check_milestone(&mut ctx, Some(p), req.milestone_id).await?;
        number = Some(
            sqlx::query_scalar(
                "UPDATE projects SET next_task_number = next_task_number + 1 WHERE id = $1
                 RETURNING next_task_number - 1",
            )
            .bind(p)
            .fetch_one(ctx.tx.conn())
            .await?,
        );
    } else if req.milestone_id.is_some() {
        return Err(invalid("milestone_id", "only project tasks have milestones"));
    }
    let assignee = req.assignee_user_id.unwrap_or(Some(ctx.user.user_id));
    let (branch_id, department_id) = placement_for(&mut ctx, req.project_id, assignee, member).await?;
    let custom =
        entity::apply(&mut ctx, "task", &json!({}), Some(&req.custom.clone().unwrap_or_default()), None).await?;
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO tasks (company_id, project_id, number, milestone_id, title, description, status, priority,
                            start_date, due_date, estimate_minutes, recurrence, assignee_user_id, branch_id,
                            department_id, created_by, position, custom_data)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16,
                 (SELECT coalesce(max(position), 0) + $17 FROM tasks
                   WHERE status = $7 AND project_id IS NOT DISTINCT FROM $2 AND deleted_at IS NULL), $18)
         RETURNING id",
    )
    .bind(ctx.company_id())
    .bind(req.project_id)
    .bind(number)
    .bind(req.milestone_id)
    .bind(&title)
    .bind(&description)
    .bind(status)
    .bind(priority)
    .bind(req.start_date)
    .bind(req.due_date)
    .bind(req.estimate_minutes)
    .bind(&recurrence)
    .bind(assignee)
    .bind(branch_id)
    .bind(department_id)
    .bind(ctx.user.user_id)
    .bind(STEP)
    .bind(&custom)
    .fetch_one(ctx.tx.conn())
    .await?;
    automation::emit(&mut ctx, "task", "created", id, &[]).await?;
    ctx.audit(&meta, "work.task.created", "task", id, json!({ "title": title, "project_id": req.project_id })).await?;
    let t = load(&mut ctx, id).await?;
    if let Some(u) = t.assignee_user_id {
        let me = ctx.user.user_id;
        crate::notify::push(
            ctx.tx.conn(),
            Some(me),
            u,
            "task.assigned",
            &format!("New task for you: {}", t.title),
            t.due_date.map(|d| format!("Due {d}")).as_deref(),
            &format!("/work/task?id={id}"),
        )
        .await?;
    }
    let d = detail(&mut ctx, t).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(d)))
}

/// Block completing a task while any of its dependencies is unfinished.
async fn check_can_finish(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<()> {
    let open: Vec<String> = sqlx::query_scalar(
        "SELECT coalesce(p.code || '-' || x.number, x.title) FROM task_dependencies d
           JOIN tasks x ON x.id = d.depends_on_id LEFT JOIN projects p ON p.id = x.project_id
          WHERE d.task_id = $1 AND x.status <> 'done' AND x.deleted_at IS NULL
          ORDER BY x.created_at LIMIT 3",
    )
    .bind(id)
    .fetch_all(ctx.tx.conn())
    .await?;
    if open.is_empty() { Ok(()) } else { Err(invalid("status", &format!("finish {} first", open.join(", ")))) }
}

/// When a repeating task is done, create its next occurrence (unassigned
/// checklist items reset). Returns the new task's id.
async fn spawn_next(ctx: &mut CompanyCtx, t: &Task) -> AppResult<Option<Uuid>> {
    let Some(rule) = t.recurrence.as_ref().and_then(Recurrence::from_value) else { return Ok(None) };
    let Some(due) = t.due_date else { return Ok(None) };
    let Some(next_due) = rule.next(due) else { return Ok(None) };
    let next_start = t.start_date.map(|s| s + (next_due - due));
    let number: Option<i32> = match t.project_id {
        Some(p) => Some(
            sqlx::query_scalar(
                "UPDATE projects SET next_task_number = next_task_number + 1 WHERE id = $1
                 RETURNING next_task_number - 1",
            )
            .bind(p)
            .fetch_one(ctx.tx.conn())
            .await?,
        ),
        None => None,
    };
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO tasks (company_id, project_id, number, milestone_id, title, description, status, priority,
                            start_date, due_date, estimate_minutes, recurrence, recurrence_parent_id,
                            assignee_user_id, branch_id, department_id, created_by, position, custom_data)
         SELECT company_id, project_id, $2, NULL, title, description, 'todo', priority, $3, $4, estimate_minutes,
                recurrence, id, assignee_user_id, branch_id, department_id, created_by,
                (SELECT coalesce(max(position), 0) + $5 FROM tasks x
                  WHERE x.status = 'todo' AND x.project_id IS NOT DISTINCT FROM t.project_id AND x.deleted_at IS NULL),
                custom_data
           FROM tasks t WHERE id = $1
         RETURNING id",
    )
    .bind(t.id)
    .bind(number)
    .bind(next_start)
    .bind(next_due)
    .bind(STEP)
    .fetch_one(ctx.tx.conn())
    .await?;
    sqlx::query(
        "INSERT INTO task_checklist_items (company_id, task_id, body, done, sort_order)
         SELECT company_id, $2, body, false, sort_order FROM task_checklist_items WHERE task_id = $1",
    )
    .bind(t.id)
    .bind(id)
    .execute(ctx.tx.conn())
    .await?;
    // The series continues from the new task only.
    sqlx::query("UPDATE tasks SET recurrence = NULL WHERE id = $1").bind(t.id).execute(ctx.tx.conn()).await?;
    Ok(Some(id))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateTask {
    pub version: i32,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<String>)]
    pub description: Option<Option<String>>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub priority: Option<String>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<NaiveDate>)]
    pub start_date: Option<Option<NaiveDate>>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<NaiveDate>)]
    pub due_date: Option<Option<NaiveDate>>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<i32>)]
    pub estimate_minutes: Option<Option<i32>>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<Uuid>)]
    pub milestone_id: Option<Option<Uuid>>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<Recurrence>)]
    pub recurrence: Option<Option<Recurrence>>,
    /// Custom field values to change, by key (`null` clears one); keys
    /// left out keep their values.
    #[serde(default)]
    #[schema(value_type = Option<Object>)]
    pub custom: Option<Map<String, Value>>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TaskSaved {
    #[serde(flatten)]
    pub detail: TaskDetail,
    /// The next occurrence created when a repeating task was completed.
    pub next_task_id: Option<Uuid>,
}

#[utoipa::path(patch, path = "/api/v1/tasks/{id}", tag = "work", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)), request_body = UpdateTask,
    responses((status = 200, body = TaskSaved), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn update(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<UpdateTask>,
) -> AppResult<Json<TaskSaved>> {
    let cur = load_for_edit(&mut ctx, id).await?;
    if cur.version != req.version {
        return Err(stale());
    }
    let title = match &req.title {
        Some(t) => clean_required("title", t, 200)?,
        None => cur.title.clone(),
    };
    let description = match &req.description {
        None => cur.description.clone(),
        Some(d) => clean_optional("description", d.as_deref().unwrap_or(""), 8000)?,
    };
    let status = req.status.clone().unwrap_or_else(|| cur.status.clone());
    if !STATUSES.contains(&status.as_str()) {
        return Err(invalid("status", "unknown status"));
    }
    let priority = req.priority.clone().unwrap_or_else(|| cur.priority.clone());
    check_priority(&priority)?;
    let start = req.start_date.unwrap_or(cur.start_date);
    let due = req.due_date.unwrap_or(cur.due_date);
    check_dates(start, due)?;
    let estimate = req.estimate_minutes.unwrap_or(cur.estimate_minutes);
    check_estimate(estimate)?;
    let milestone = req.milestone_id.unwrap_or(cur.milestone_id);
    if milestone != cur.milestone_id {
        if cur.project_id.is_none() && milestone.is_some() {
            return Err(invalid("milestone_id", "only project tasks have milestones"));
        }
        check_milestone(&mut ctx, cur.project_id, milestone).await?;
    }
    let recurrence = match &req.recurrence {
        None => cur.recurrence.clone().filter(|_| due.is_some()),
        Some(r) => clean_recurrence(r.as_ref(), due)?,
    };
    if cur.recurrence.is_some() && due.is_none() && req.recurrence.is_none() {
        return Err(invalid("due_date", "a repeating task needs a due date; stop repeating it first"));
    }
    let finishing = status == "done" && cur.status != "done";
    if finishing {
        check_can_finish(&mut ctx, id).await?;
    }
    let custom = entity::apply(&mut ctx, "task", &cur.custom_data, req.custom.as_ref(), Some(id)).await?;
    let mut changes = Map::new();
    diff(&mut changes, "custom", cur.custom_data.clone(), custom.clone());
    diff(&mut changes, "title", json!(cur.title), json!(title));
    diff(&mut changes, "description", json!(cur.description), json!(description));
    diff(&mut changes, "status", json!(cur.status), json!(status));
    diff(&mut changes, "priority", json!(cur.priority), json!(priority));
    diff(&mut changes, "start_date", json!(cur.start_date), json!(start));
    diff(&mut changes, "due_date", json!(cur.due_date), json!(due));
    diff(&mut changes, "estimate_minutes", json!(cur.estimate_minutes), json!(estimate));
    diff(&mut changes, "milestone_id", json!(cur.milestone_id), json!(milestone));
    diff(&mut changes, "recurrence", json!(cur.recurrence), json!(recurrence));
    let mut next_task_id = None;
    if !changes.is_empty() {
        let n = sqlx::query(
            "UPDATE tasks SET title = $3, description = $4, status = $5, priority = $6, start_date = $7, due_date = $8,
                    estimate_minutes = $9, milestone_id = $10, recurrence = $11,
                    completed_at = CASE WHEN $5 = 'done' THEN coalesce(completed_at, now()) END,
                    position = CASE WHEN $5 <> status THEN
                        (SELECT coalesce(max(x.position), 0) + $12 FROM tasks x WHERE x.status = $5
                            AND x.project_id IS NOT DISTINCT FROM tasks.project_id AND x.deleted_at IS NULL)
                        ELSE position END, custom_data = $13
              WHERE id = $1 AND version = $2",
        )
        .bind(id)
        .bind(req.version)
        .bind(&title)
        .bind(&description)
        .bind(&status)
        .bind(&priority)
        .bind(start)
        .bind(due)
        .bind(estimate)
        .bind(milestone)
        .bind(&recurrence)
        .bind(STEP)
        .bind(&custom)
        .execute(ctx.tx.conn())
        .await?
        .rows_affected();
        if n == 0 {
            return Err(stale());
        }
        if finishing {
            let saved = load(&mut ctx, id).await?;
            next_task_id = spawn_next(&mut ctx, &saved).await?;
        }
        let extra: &[&str] = if finishing { &["completed"] } else { &[] };
        automation::emit_update(&mut ctx, "task", id, &changes, extra).await?;
        ctx.audit(&meta, "work.task.updated", "task", id, Value::Object(changes)).await?;
    }
    let t = load(&mut ctx, id).await?;
    let detail = detail(&mut ctx, t).await?;
    ctx.commit().await?;
    Ok(Json(TaskSaved { detail, next_task_id }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct MoveTask {
    pub version: i32,
    pub status: String,
    /// Place right after this card in the target column (same project scope); `null` = top.
    #[serde(default)]
    pub after_id: Option<Uuid>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct MovedTask {
    #[serde(flatten)]
    pub task: Task,
    pub next_task_id: Option<Uuid>,
}

/// Move a card on the board (status and/or order).
#[utoipa::path(post, path = "/api/v1/tasks/{id}/move", tag = "work", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)), request_body = MoveTask,
    responses((status = 200, body = MovedTask), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn move_card(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<MoveTask>,
) -> AppResult<Json<MovedTask>> {
    let cur = load_for_edit(&mut ctx, id).await?;
    if cur.version != req.version {
        return Err(stale());
    }
    if !STATUSES.contains(&req.status.as_str()) {
        return Err(invalid("status", "unknown status"));
    }
    if req.after_id == Some(id) {
        return Err(invalid("after_id", "a card cannot follow itself"));
    }
    let finishing = req.status == "done" && cur.status != "done";
    if finishing {
        check_can_finish(&mut ctx, id).await?;
    }
    let position = place(&mut ctx, id, &req.status, req.after_id).await?;
    let n = sqlx::query(
        "UPDATE tasks SET status = $3, position = $4,
                completed_at = CASE WHEN $3 = 'done' THEN coalesce(completed_at, now()) END
          WHERE id = $1 AND version = $2",
    )
    .bind(id)
    .bind(req.version)
    .bind(&req.status)
    .bind(position)
    .execute(ctx.tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(stale());
    }
    let mut next_task_id = None;
    if req.status != cur.status {
        if finishing {
            let saved = load(&mut ctx, id).await?;
            next_task_id = spawn_next(&mut ctx, &saved).await?;
        }
        let mut changes = serde_json::Map::new();
        changes.insert("status".into(), json!({ "from": cur.status, "to": req.status }));
        let extra: &[&str] = if finishing { &["completed"] } else { &[] };
        automation::emit_update(&mut ctx, "task", id, &changes, extra).await?;
        ctx.audit(&meta, "work.task.moved", "task", id, json!({ "from": cur.status, "to": req.status })).await?;
    }
    let task = load(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(MovedTask { task, next_task_id }))
}

/// A position after `after_id` (or on top) among cards with the same status
/// in the same project (personal tasks share one lane).
async fn place(ctx: &mut CompanyCtx, id: Uuid, status: &str, after_id: Option<Uuid>) -> AppResult<f64> {
    let project: Option<Uuid> =
        sqlx::query_scalar("SELECT project_id FROM tasks WHERE id = $1").bind(id).fetch_one(ctx.tx.conn()).await?;
    for attempt in 0..2 {
        let before: Option<f64> = match after_id {
            None => None,
            Some(a) => Some(
                sqlx::query_scalar(
                    "SELECT position FROM tasks WHERE id = $1 AND status = $2 AND deleted_at IS NULL
                        AND project_id IS NOT DISTINCT FROM $3",
                )
                .bind(a)
                .bind(status)
                .bind(project)
                .fetch_optional(ctx.tx.conn())
                .await?
                .ok_or_else(|| invalid("after_id", "must be a card in the target column"))?,
            ),
        };
        let next: Option<f64> = sqlx::query_scalar(
            "SELECT min(position) FROM tasks
              WHERE status = $1 AND id <> $2 AND deleted_at IS NULL AND project_id IS NOT DISTINCT FROM $4
                AND ($3::float8 IS NULL OR position > $3)",
        )
        .bind(status)
        .bind(id)
        .bind(before)
        .bind(project)
        .fetch_one(ctx.tx.conn())
        .await?;
        if let Some(p) = between(before, next) {
            return Ok(p);
        }
        if attempt == 0 {
            sqlx::query(
                "UPDATE tasks t SET position = r.rn * $2
                   FROM (SELECT id, row_number() OVER (ORDER BY position, created_at) AS rn FROM tasks
                          WHERE status = $1 AND id <> $3 AND deleted_at IS NULL AND project_id IS NOT DISTINCT FROM $4) r
                  WHERE t.id = r.id",
            )
            .bind(status)
            .bind(STEP)
            .bind(id)
            .bind(project)
            .execute(ctx.tx.conn())
            .await?;
        }
    }
    Err(AppError::Conflict("could not place the card; reload the board".into()))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct AssignTask {
    pub version: i32,
    /// `null` leaves the task unassigned.
    pub assignee_user_id: Option<Uuid>,
}

#[utoipa::path(post, path = "/api/v1/tasks/{id}/assign", tag = "work", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)), request_body = AssignTask,
    responses((status = 200, body = Task), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn assign(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<AssignTask>,
) -> AppResult<Json<Task>> {
    let cur = load(&mut ctx, id).await?;
    // Taking an unassigned task, or handing back your own, only needs edit rights.
    let self_service = (cur.assignee_user_id.is_none() && req.assignee_user_id == Some(ctx.user.user_id))
        || (cur.assignee_user_id == Some(ctx.user.user_id) && req.assignee_user_id.is_none());
    if !(cur.can_assign || (self_service && cur.can_edit)) {
        return Err(forbid("reassign"));
    }
    if cur.version != req.version {
        return Err(stale());
    }
    if req.assignee_user_id == cur.assignee_user_id {
        ctx.commit().await?;
        return Ok(Json(cur));
    }
    let member = match cur.project_id {
        Some(p) => {
            let me = ctx.user.user_id;
            super::is_member(&mut ctx, p, me).await?
        }
        None => false,
    };
    let (branch_id, department_id) = if self_service {
        match req.assignee_user_id {
            Some(u) => {
                let pl = owner_placement(&mut ctx, "assignee_user_id", u).await?;
                if let Some(p) = cur.project_id {
                    projects::add_member(&mut ctx, p, u, "assignee_user_id").await?;
                }
                pl
            }
            None => (cur.branch_id, cur.department_id),
        }
    } else {
        placement_for(&mut ctx, cur.project_id, req.assignee_user_id, member).await?
    };
    let n = sqlx::query(
        "UPDATE tasks SET assignee_user_id = $3, branch_id = $4, department_id = $5 WHERE id = $1 AND version = $2",
    )
    .bind(id)
    .bind(req.version)
    .bind(req.assignee_user_id)
    .bind(branch_id)
    .bind(department_id)
    .execute(ctx.tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(stale());
    }
    if let Some(u) = req.assignee_user_id {
        automation::emit(&mut ctx, "task", "assigned", id, &["owner_user_id".into()]).await?;
        let me = ctx.user.user_id;
        crate::notify::push(
            ctx.tx.conn(),
            Some(me),
            u,
            "task.assigned",
            &format!("Task assigned to you: {}", cur.title),
            cur.due_date.map(|d| format!("Due {d}")).as_deref(),
            &format!("/work/task?id={id}"),
        )
        .await?;
    }
    ctx.audit(
        &meta,
        "work.task.assigned",
        "task",
        id,
        json!({ "from": cur.assignee_user_id, "to": req.assignee_user_id }),
    )
    .await?;
    // The caller may no longer see the task once it moves out of their scope.
    let mut t: Task = sqlx::query_as(&format!("{SELECT} WHERE t.id = $1")).bind(id).fetch_one(ctx.tx.conn()).await?;
    let mine = my_projects(&mut ctx).await?;
    annotate(&ctx, &mut t, &mine);
    ctx.commit().await?;
    Ok(Json(t))
}

#[utoipa::path(delete, path = "/api/v1/tasks/{id}", tag = "work", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    responses((status = 204), (status = 403), (status = 404)))]
pub async fn delete(mut ctx: CompanyCtx, meta: ClientMeta, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    let cur = load(&mut ctx, id).await?;
    if !cur.can_delete {
        return Err(forbid("delete"));
    }
    sqlx::query("DELETE FROM task_dependencies WHERE task_id = $1 OR depends_on_id = $1")
        .bind(id)
        .execute(ctx.tx.conn())
        .await?;
    sqlx::query("UPDATE tasks SET deleted_at = now() WHERE id = $1").bind(id).execute(ctx.tx.conn()).await?;
    ctx.audit(&meta, "work.task.deleted", "task", id, json!({ "title": cur.title, "key": cur.key })).await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct AddDependency {
    pub depends_on_id: Uuid,
}

/// Make this task wait for another (same project, or both personal), refusing cycles.
#[utoipa::path(post, path = "/api/v1/tasks/{id}/dependencies", tag = "work", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)), request_body = AddDependency,
    responses((status = 200, body = TaskDetail), (status = 403), (status = 404), (status = 422)))]
pub async fn add_dependency(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<AddDependency>,
) -> AppResult<Json<TaskDetail>> {
    let t = load_for_edit(&mut ctx, id).await?;
    if req.depends_on_id == id {
        return Err(invalid("depends_on_id", "a task cannot wait for itself"));
    }
    let other = load(&mut ctx, req.depends_on_id).await.map_err(|_| invalid("depends_on_id", "unknown task"))?;
    if other.project_id != t.project_id {
        return Err(invalid("depends_on_id", "must be a task of the same project"));
    }
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM task_dependencies WHERE task_id = $1")
        .bind(id)
        .fetch_one(ctx.tx.conn())
        .await?;
    if count >= MAX_DEPENDENCIES {
        return Err(invalid("depends_on_id", "a task can wait for at most 50 others"));
    }
    // A cycle exists if `id` is reachable from `depends_on_id` by following dependencies.
    let cycle: bool = sqlx::query_scalar(
        "WITH RECURSIVE up(t) AS (
             SELECT depends_on_id FROM task_dependencies WHERE task_id = $1
             UNION
             SELECT d.depends_on_id FROM task_dependencies d JOIN up ON d.task_id = up.t
         ) SELECT EXISTS (SELECT 1 FROM up WHERE t = $2)",
    )
    .bind(req.depends_on_id)
    .bind(id)
    .fetch_one(ctx.tx.conn())
    .await?;
    if cycle {
        return Err(invalid("depends_on_id", "this would make the tasks wait for each other"));
    }
    let n = sqlx::query(
        "INSERT INTO task_dependencies (company_id, task_id, depends_on_id) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
    )
    .bind(ctx.company_id())
    .bind(id)
    .bind(req.depends_on_id)
    .execute(ctx.tx.conn())
    .await?
    .rows_affected();
    if n > 0 {
        ctx.audit(&meta, "work.task.dependency_added", "task", id, json!({ "depends_on_id": req.depends_on_id }))
            .await?;
    }
    let t = load(&mut ctx, id).await?;
    let d = detail(&mut ctx, t).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[utoipa::path(delete, path = "/api/v1/tasks/{id}/dependencies/{depends_on_id}", tag = "work", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path), ("depends_on_id" = Uuid, Path)),
    responses((status = 200, body = TaskDetail), (status = 403), (status = 404)))]
pub async fn remove_dependency(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path((id, dep)): Path<(Uuid, Uuid)>,
) -> AppResult<Json<TaskDetail>> {
    load_for_edit(&mut ctx, id).await?;
    let n = sqlx::query("DELETE FROM task_dependencies WHERE task_id = $1 AND depends_on_id = $2")
        .bind(id)
        .bind(dep)
        .execute(ctx.tx.conn())
        .await?
        .rows_affected();
    if n > 0 {
        ctx.audit(&meta, "work.task.dependency_removed", "task", id, json!({ "depends_on_id": dep })).await?;
    }
    let t = load(&mut ctx, id).await?;
    let d = detail(&mut ctx, t).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewChecklistItem {
    pub body: String,
}

#[utoipa::path(post, path = "/api/v1/tasks/{id}/checklist", tag = "work", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)), request_body = NewChecklistItem,
    responses((status = 201, body = Vec<ChecklistItem>), (status = 403), (status = 404), (status = 422)))]
pub async fn add_checklist_item(
    mut ctx: CompanyCtx,
    Path(id): Path<Uuid>,
    Json(req): Json<NewChecklistItem>,
) -> AppResult<(StatusCode, Json<Vec<ChecklistItem>>)> {
    load_for_edit(&mut ctx, id).await?;
    let body = clean_required("body", &req.body, 300)?;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM task_checklist_items WHERE task_id = $1")
        .bind(id)
        .fetch_one(ctx.tx.conn())
        .await?;
    if count >= MAX_CHECKLIST {
        return Err(invalid("body", "a checklist can have at most 100 items"));
    }
    sqlx::query(
        "INSERT INTO task_checklist_items (company_id, task_id, body, sort_order)
         VALUES ($1, $2, $3, (SELECT coalesce(max(sort_order), 0) + 1 FROM task_checklist_items WHERE task_id = $2))",
    )
    .bind(ctx.company_id())
    .bind(id)
    .bind(&body)
    .execute(ctx.tx.conn())
    .await?;
    let list = checklist(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(list)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateChecklistItem {
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub done: Option<bool>,
}

async fn item_task(ctx: &mut CompanyCtx, item: Uuid) -> AppResult<Uuid> {
    sqlx::query_scalar("SELECT task_id FROM task_checklist_items WHERE id = $1")
        .bind(item)
        .fetch_optional(ctx.tx.conn())
        .await?
        .ok_or(AppError::NotFound)
}

#[utoipa::path(patch, path = "/api/v1/checklist-items/{id}", tag = "work", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)), request_body = UpdateChecklistItem,
    responses((status = 200, body = Vec<ChecklistItem>), (status = 403), (status = 404), (status = 422)))]
pub async fn update_checklist_item(
    mut ctx: CompanyCtx,
    Path(item): Path<Uuid>,
    Json(req): Json<UpdateChecklistItem>,
) -> AppResult<Json<Vec<ChecklistItem>>> {
    let task = item_task(&mut ctx, item).await?;
    load_for_edit(&mut ctx, task).await?;
    let body = match &req.body {
        Some(b) => Some(clean_required("body", b, 300)?),
        None => None,
    };
    sqlx::query("UPDATE task_checklist_items SET body = coalesce($2, body), done = coalesce($3, done) WHERE id = $1")
        .bind(item)
        .bind(&body)
        .bind(req.done)
        .execute(ctx.tx.conn())
        .await?;
    let list = checklist(&mut ctx, task).await?;
    ctx.commit().await?;
    Ok(Json(list))
}

#[utoipa::path(delete, path = "/api/v1/checklist-items/{id}", tag = "work", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    responses((status = 200, body = Vec<ChecklistItem>), (status = 403), (status = 404)))]
pub async fn delete_checklist_item(mut ctx: CompanyCtx, Path(item): Path<Uuid>) -> AppResult<Json<Vec<ChecklistItem>>> {
    let task = item_task(&mut ctx, item).await?;
    load_for_edit(&mut ctx, task).await?;
    sqlx::query("DELETE FROM task_checklist_items WHERE id = $1").bind(item).execute(ctx.tx.conn()).await?;
    let list = checklist(&mut ctx, task).await?;
    ctx.commit().await?;
    Ok(Json(list))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewComment {
    pub body: String,
}

/// Anyone who can see a task can comment on it.
#[utoipa::path(post, path = "/api/v1/tasks/{id}/comments", tag = "work", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)), request_body = NewComment,
    responses((status = 201, body = TaskDetail), (status = 404), (status = 422)))]
pub async fn add_comment(
    mut ctx: CompanyCtx,
    Path(id): Path<Uuid>,
    Json(req): Json<NewComment>,
) -> AppResult<(StatusCode, Json<TaskDetail>)> {
    ctx.principal.require(&WORK_TASKS_VIEW)?;
    let t = load(&mut ctx, id).await?;
    let body = clean_required("body", &req.body, 4000)?;
    sqlx::query("INSERT INTO task_comments (company_id, task_id, author_user_id, body) VALUES ($1, $2, $3, $4)")
        .bind(ctx.company_id())
        .bind(id)
        .bind(ctx.user.user_id)
        .bind(&body)
        .execute(ctx.tx.conn())
        .await?;
    let t = load(&mut ctx, t.id).await?;
    let d = detail(&mut ctx, t).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(d)))
}

#[utoipa::path(delete, path = "/api/v1/task-comments/{id}", tag = "work", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    responses((status = 204), (status = 403), (status = 404)))]
pub async fn delete_comment(mut ctx: CompanyCtx, meta: ClientMeta, Path(cid): Path<Uuid>) -> AppResult<StatusCode> {
    let row: Option<(Uuid, Uuid)> = sqlx::query_as("SELECT task_id, author_user_id FROM task_comments WHERE id = $1")
        .bind(cid)
        .fetch_optional(ctx.tx.conn())
        .await?;
    let (task, author) = row.ok_or(AppError::NotFound)?;
    let t = load(&mut ctx, task).await?;
    if author != ctx.user.user_id && !t.can_delete {
        return Err(AppError::Forbidden("only the author can delete this comment".into()));
    }
    sqlx::query("DELETE FROM task_comments WHERE id = $1").bind(cid).execute(ctx.tx.conn()).await?;
    if author != ctx.user.user_id {
        ctx.audit(&meta, "work.comment.deleted", "task", task, json!({ "comment_id": cid, "author": author })).await?;
    }
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
