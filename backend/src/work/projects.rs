//! Projects with their members and milestones, and the timeline (Gantt)
//! view of a project's tasks.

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

use super::{permits_or_involved, project_visible, require_project_visible};
use crate::{
    auth::invalid,
    authz::{
        RecordAttrs,
        catalog::{
            CRM_CUSTOMERS_VIEW, WORK_PROJECTS_CREATE, WORK_PROJECTS_DELETE, WORK_PROJECTS_EDIT, WORK_PROJECTS_VIEW,
            WORK_TASKS_CREATE,
        },
    },
    company::{CompanyCtx, clean_optional, clean_required, diff, nullable, stale},
    crm::{customer_attrs, like_pattern, owner_placement, paging},
    error::{AppError, AppResult},
    http::client::ClientMeta,
};

pub const STATUSES: [&str; 5] = ["planned", "active", "on_hold", "completed", "cancelled"];
const MAX_MEMBERS: i64 = 200;
const MAX_MILESTONES: i64 = 100;

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct Project {
    pub id: Uuid,
    pub code: String,
    pub name: String,
    pub description: Option<String>,
    pub customer_id: Option<Uuid>,
    pub customer_name: Option<String>,
    /// `planned`, `active`, `on_hold`, `completed` or `cancelled`.
    pub status: String,
    pub start_date: Option<NaiveDate>,
    pub due_date: Option<NaiveDate>,
    pub color: String,
    pub owner_user_id: Option<Uuid>,
    pub owner_name: Option<String>,
    pub branch_id: Option<Uuid>,
    pub department_id: Option<Uuid>,
    pub member_count: i64,
    pub task_count: i64,
    pub done_count: i64,
    pub overdue_count: i64,
    pub logged_minutes: i64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub version: i32,
    #[sqlx(skip)]
    pub is_member: bool,
    #[sqlx(skip)]
    pub can_edit: bool,
    #[sqlx(skip)]
    pub can_delete: bool,
    #[sqlx(skip)]
    pub can_create_tasks: bool,
}

const SELECT: &str = "SELECT p.id, p.code, p.name, p.description, p.customer_id, c.display_name AS customer_name,
        p.status, p.start_date, p.due_date, p.color, p.owner_user_id, coalesce(u.display_name, u.full_name) AS owner_name,
        p.branch_id, p.department_id,
        (SELECT count(*) FROM project_members m WHERE m.project_id = p.id) AS member_count,
        (SELECT count(*) FROM tasks t WHERE t.project_id = p.id AND t.deleted_at IS NULL) AS task_count,
        (SELECT count(*) FROM tasks t WHERE t.project_id = p.id AND t.deleted_at IS NULL AND t.status = 'done') AS done_count,
        (SELECT count(*) FROM tasks t WHERE t.project_id = p.id AND t.deleted_at IS NULL AND t.status <> 'done'
            AND t.due_date < current_date) AS overdue_count,
        (SELECT coalesce(sum(e.minutes), 0)::bigint FROM time_entries e JOIN tasks t ON t.id = e.task_id
          WHERE t.project_id = p.id AND t.deleted_at IS NULL) AS logged_minutes,
        p.created_at, p.updated_at, p.version
   FROM projects p
   LEFT JOIN customers c ON c.id = p.customer_id
   LEFT JOIN users u ON u.id = p.owner_user_id";

pub fn attrs(p: &Project) -> RecordAttrs {
    RecordAttrs { owner_user_id: p.owner_user_id, branch_id: p.branch_id, department_id: p.department_id }
}

async fn annotate(ctx: &mut CompanyCtx, p: &mut Project) -> AppResult<()> {
    let me = ctx.user.user_id;
    p.is_member = super::is_member(ctx, p.id, me).await?;
    let a = attrs(p);
    p.can_edit = ctx.principal.decide(&WORK_PROJECTS_EDIT).permits(&ctx.principal, &a);
    p.can_delete = ctx.principal.decide(&WORK_PROJECTS_DELETE).permits(&ctx.principal, &a);
    p.can_create_tasks = permits_or_involved(&ctx.principal.decide(&WORK_TASKS_CREATE), ctx, &a, p.is_member);
    Ok(())
}

pub async fn load(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<Project> {
    let mut p: Project = sqlx::query_as(&format!("{SELECT} WHERE p.id = $1 AND p.deleted_at IS NULL"))
        .bind(id)
        .fetch_optional(ctx.tx.conn())
        .await?
        .ok_or(AppError::NotFound)?;
    annotate(ctx, &mut p).await?;
    Ok(p)
}

/// Load a project the caller may see (404 otherwise).
async fn load_visible(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<Project> {
    let p = load(ctx, id).await?;
    if !(p.is_member || ctx.principal.decide(&WORK_PROJECTS_VIEW).permits(&ctx.principal, &attrs(&p))) {
        return Err(AppError::NotFound);
    }
    Ok(p)
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct ProjectQuery {
    /// Name or code contains this text.
    pub q: Option<String>,
    /// `current` (default: planned, active, on hold), `all`, or one status.
    pub status: Option<String>,
    /// `me`: projects I own or belong to.
    pub mine: Option<bool>,
    pub customer_id: Option<Uuid>,
    pub page: Option<i64>,
    pub per_page: Option<i64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ProjectPage {
    pub data: Vec<Project>,
    pub total: i64,
    pub page: i64,
    pub per_page: i64,
    pub can_create: bool,
}

#[utoipa::path(get, path = "/api/v1/projects", tag = "work", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ProjectQuery),
    responses((status = 200, body = ProjectPage), (status = 403), (status = 422)))]
pub async fn list(mut ctx: CompanyCtx, Query(q): Query<ProjectQuery>) -> AppResult<Json<ProjectPage>> {
    let filter = ctx.principal.decide(&WORK_PROJECTS_VIEW).scope_filter(&ctx.principal);
    let status = q.status.as_deref().unwrap_or("current");
    if status != "current" && status != "all" && !STATUSES.contains(&status) {
        return Err(invalid("status", "unknown status"));
    }
    let (page, per_page, offset) = paging(q.page, q.per_page);
    let pattern = like_pattern(q.q.as_deref());
    let wh = format!(
        "p.deleted_at IS NULL AND {}
          AND ($3::text IS NULL OR p.name ILIKE $3 OR p.code ILIKE $3)
          AND ($4 = 'all' OR ($4 = 'current' AND p.status IN ('planned', 'active', 'on_hold')) OR p.status = $4)
          AND (NOT $5 OR p.owner_user_id = $2
               OR EXISTS (SELECT 1 FROM project_members pm WHERE pm.project_id = p.id AND pm.user_id = $2))
          AND ($6::uuid IS NULL OR p.customer_id = $6)",
        project_visible(1, 2)
    );
    let total: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM projects p WHERE {wh}"))
        .bind(&filter)
        .bind(ctx.user.user_id)
        .bind(&pattern)
        .bind(status)
        .bind(q.mine.unwrap_or(false))
        .bind(q.customer_id)
        .fetch_one(ctx.tx.conn())
        .await?;
    let mut rows: Vec<Project> = sqlx::query_as(&format!(
        "{SELECT} WHERE {wh}
          ORDER BY array_position(ARRAY['active','planned','on_hold','completed','cancelled'], p.status),
                   p.due_date NULLS LAST, lower(p.name) LIMIT $7 OFFSET $8"
    ))
    .bind(&filter)
    .bind(ctx.user.user_id)
    .bind(&pattern)
    .bind(status)
    .bind(q.mine.unwrap_or(false))
    .bind(q.customer_id)
    .bind(per_page)
    .bind(offset)
    .fetch_all(ctx.tx.conn())
    .await?;
    for p in &mut rows {
        annotate(&mut ctx, p).await?;
    }
    let can_create = ctx.principal.decide(&WORK_PROJECTS_CREATE).is_allowed();
    ctx.commit().await?;
    Ok(Json(ProjectPage { data: rows, total, page, per_page, can_create }))
}

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct ProjectMember {
    pub user_id: Uuid,
    pub name: String,
    pub job_title: Option<String>,
    pub open_tasks: i64,
    pub added_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct Milestone {
    pub id: Uuid,
    pub project_id: Uuid,
    pub name: String,
    pub due_date: NaiveDate,
    pub completed_at: Option<DateTime<Utc>>,
    pub task_count: i64,
    pub done_count: i64,
    pub version: i32,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ProjectDetail {
    #[serde(flatten)]
    pub project: Project,
    pub members: Vec<ProjectMember>,
    pub milestones: Vec<Milestone>,
}

async fn members(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<Vec<ProjectMember>> {
    Ok(sqlx::query_as(
        "SELECT m.user_id, coalesce(u.display_name, u.full_name) AS name, cm.job_title,
                (SELECT count(*) FROM tasks t WHERE t.project_id = m.project_id AND t.assignee_user_id = m.user_id
                    AND t.status <> 'done' AND t.deleted_at IS NULL) AS open_tasks,
                m.added_at
           FROM project_members m
           JOIN users u ON u.id = m.user_id
           LEFT JOIN company_memberships cm ON cm.user_id = m.user_id
          WHERE m.project_id = $1
          ORDER BY lower(coalesce(u.display_name, u.full_name))",
    )
    .bind(id)
    .fetch_all(ctx.tx.conn())
    .await?)
}

const MILESTONE_SELECT: &str = "SELECT ms.id, ms.project_id, ms.name, ms.due_date, ms.completed_at,
        (SELECT count(*) FROM tasks t WHERE t.milestone_id = ms.id AND t.deleted_at IS NULL) AS task_count,
        (SELECT count(*) FROM tasks t WHERE t.milestone_id = ms.id AND t.deleted_at IS NULL AND t.status = 'done') AS done_count,
        ms.version
   FROM milestones ms";

pub async fn milestones(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<Vec<Milestone>> {
    Ok(sqlx::query_as(&format!("{MILESTONE_SELECT} WHERE ms.project_id = $1 ORDER BY ms.due_date, ms.name"))
        .bind(id)
        .fetch_all(ctx.tx.conn())
        .await?)
}

async fn detail(ctx: &mut CompanyCtx, project: Project) -> AppResult<ProjectDetail> {
    let members = members(ctx, project.id).await?;
    let milestones = milestones(ctx, project.id).await?;
    Ok(ProjectDetail { project, members, milestones })
}

#[utoipa::path(get, path = "/api/v1/projects/{id}", tag = "work", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    responses((status = 200, body = ProjectDetail), (status = 404)))]
pub async fn get(mut ctx: CompanyCtx, Path(id): Path<Uuid>) -> AppResult<Json<ProjectDetail>> {
    let p = load_visible(&mut ctx, id).await?;
    let d = detail(&mut ctx, p).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

fn clean_code(raw: &str) -> AppResult<String> {
    let code = raw.trim().to_ascii_uppercase();
    let ok = (2..=10).contains(&code.len())
        && code.chars().next().is_some_and(|c| c.is_ascii_uppercase())
        && code.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit());
    if !ok {
        return Err(invalid("code", "must be 2–10 letters or digits, starting with a letter"));
    }
    Ok(code)
}

fn clean_color(raw: Option<&str>) -> AppResult<Option<String>> {
    match raw.map(|c| c.trim().to_ascii_lowercase()) {
        None => Ok(None),
        Some(c) if c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit()) => Ok(Some(c)),
        Some(_) => Err(invalid("color", "must be a colour like #0f766e")),
    }
}

fn check_dates(start: Option<NaiveDate>, due: Option<NaiveDate>) -> AppResult<()> {
    if let (Some(s), Some(d)) = (start, due)
        && d < s
    {
        return Err(invalid("due_date", "must not be before the start date"));
    }
    Ok(())
}

async fn check_customer(ctx: &mut CompanyCtx, id: Option<Uuid>) -> AppResult<()> {
    if let Some(id) = id {
        let a = customer_attrs(ctx, id).await.map_err(|_| invalid("customer_id", "unknown customer"))?;
        ctx.principal.require_for(&CRM_CUSTOMERS_VIEW, &a)?;
    }
    Ok(())
}

fn code_taken(e: sqlx::Error) -> AppError {
    match &e {
        sqlx::Error::Database(d) if d.is_unique_violation() => invalid("code", "is already used by another project"),
        _ => e.into(),
    }
}

/// Add a member (no-op when already one). The user must be an active member of the company.
pub async fn add_member(ctx: &mut CompanyCtx, project_id: Uuid, user_id: Uuid, field: &str) -> AppResult<bool> {
    owner_placement(ctx, field, user_id).await?;
    let n = sqlx::query(
        "INSERT INTO project_members (company_id, project_id, user_id, added_by) VALUES ($1, $2, $3, $4)
         ON CONFLICT DO NOTHING",
    )
    .bind(ctx.company_id())
    .bind(project_id)
    .bind(user_id)
    .bind(ctx.user.user_id)
    .execute(ctx.tx.conn())
    .await?
    .rows_affected();
    Ok(n > 0)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateProject {
    /// 2–10 letters/digits, unique in the company; prefixes task numbers.
    pub code: String,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub customer_id: Option<Uuid>,
    /// Default `active`.
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub start_date: Option<NaiveDate>,
    #[serde(default)]
    pub due_date: Option<NaiveDate>,
    #[serde(default)]
    pub color: Option<String>,
    /// Defaults to the caller.
    #[serde(default)]
    pub owner_user_id: Option<Uuid>,
    /// Other people to add as members (the owner always is one).
    #[serde(default)]
    pub member_ids: Vec<Uuid>,
}

#[utoipa::path(post, path = "/api/v1/projects", tag = "work", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")), request_body = CreateProject,
    responses((status = 201, body = ProjectDetail), (status = 403), (status = 422)))]
pub async fn create(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Json(req): Json<CreateProject>,
) -> AppResult<(StatusCode, Json<ProjectDetail>)> {
    ctx.principal.require(&WORK_PROJECTS_CREATE)?;
    let code = clean_code(&req.code)?;
    let name = clean_required("name", &req.name, 120)?;
    let description = clean_optional("description", req.description.as_deref().unwrap_or(""), 4000)?;
    let status = req.status.as_deref().unwrap_or("active");
    if !STATUSES.contains(&status) {
        return Err(invalid("status", "unknown status"));
    }
    check_dates(req.start_date, req.due_date)?;
    let color = clean_color(req.color.as_deref())?.unwrap_or_else(|| "#0f766e".into());
    check_customer(&mut ctx, req.customer_id).await?;
    if req.member_ids.len() as i64 > MAX_MEMBERS {
        return Err(invalid("member_ids", "a project can have at most 200 members"));
    }
    let owner = req.owner_user_id.unwrap_or(ctx.user.user_id);
    let (branch_id, department_id) = owner_placement(&mut ctx, "owner_user_id", owner).await?;
    ctx.principal
        .require_for(&WORK_PROJECTS_CREATE, &RecordAttrs { owner_user_id: Some(owner), branch_id, department_id })?;
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO projects (company_id, code, name, description, customer_id, status, start_date, due_date, color,
                               owner_user_id, branch_id, department_id, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13) RETURNING id",
    )
    .bind(ctx.company_id())
    .bind(&code)
    .bind(&name)
    .bind(&description)
    .bind(req.customer_id)
    .bind(status)
    .bind(req.start_date)
    .bind(req.due_date)
    .bind(&color)
    .bind(owner)
    .bind(branch_id)
    .bind(department_id)
    .bind(ctx.user.user_id)
    .fetch_one(ctx.tx.conn())
    .await
    .map_err(code_taken)?;
    add_member(&mut ctx, id, owner, "owner_user_id").await?;
    for u in &req.member_ids {
        add_member(&mut ctx, id, *u, "member_ids").await?;
    }
    ctx.audit(&meta, "work.project.created", "project", id, json!({ "code": code, "name": name })).await?;
    let p = load(&mut ctx, id).await?;
    let d = detail(&mut ctx, p).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(d)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateProject {
    pub version: i32,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<String>)]
    pub description: Option<Option<String>>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<Uuid>)]
    pub customer_id: Option<Option<Uuid>>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<NaiveDate>)]
    pub start_date: Option<Option<NaiveDate>>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<NaiveDate>)]
    pub due_date: Option<Option<NaiveDate>>,
    #[serde(default)]
    pub color: Option<String>,
    /// The new owner becomes a member.
    #[serde(default)]
    pub owner_user_id: Option<Uuid>,
}

#[utoipa::path(patch, path = "/api/v1/projects/{id}", tag = "work", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)), request_body = UpdateProject,
    responses((status = 200, body = ProjectDetail), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn update(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<UpdateProject>,
) -> AppResult<Json<ProjectDetail>> {
    let cur = load_visible(&mut ctx, id).await?;
    ctx.principal.require_for(&WORK_PROJECTS_EDIT, &attrs(&cur))?;
    if cur.version != req.version {
        return Err(stale());
    }
    let code = match &req.code {
        Some(c) => clean_code(c)?,
        None => cur.code.clone(),
    };
    let name = match &req.name {
        Some(n) => clean_required("name", n, 120)?,
        None => cur.name.clone(),
    };
    let description = match &req.description {
        None => cur.description.clone(),
        Some(d) => clean_optional("description", d.as_deref().unwrap_or(""), 4000)?,
    };
    let customer_id = match req.customer_id {
        None => cur.customer_id,
        Some(c) => {
            if c != cur.customer_id {
                check_customer(&mut ctx, c).await?;
            }
            c
        }
    };
    let status = req.status.clone().unwrap_or_else(|| cur.status.clone());
    if !STATUSES.contains(&status.as_str()) {
        return Err(invalid("status", "unknown status"));
    }
    let start = req.start_date.unwrap_or(cur.start_date);
    let due = req.due_date.unwrap_or(cur.due_date);
    check_dates(start, due)?;
    let color = clean_color(req.color.as_deref())?.unwrap_or_else(|| cur.color.clone());
    let owner = req.owner_user_id.or(cur.owner_user_id);
    let (branch_id, department_id) = match req.owner_user_id {
        Some(o) if Some(o) != cur.owner_user_id => {
            let placed = owner_placement(&mut ctx, "owner_user_id", o).await?;
            ctx.principal.require_for(
                &WORK_PROJECTS_EDIT,
                &RecordAttrs { owner_user_id: Some(o), branch_id: placed.0, department_id: placed.1 },
            )?;
            add_member(&mut ctx, id, o, "owner_user_id").await?;
            placed
        }
        _ => (cur.branch_id, cur.department_id),
    };
    let mut changes = Map::new();
    diff(&mut changes, "code", json!(cur.code), json!(code));
    diff(&mut changes, "name", json!(cur.name), json!(name));
    diff(&mut changes, "description", json!(cur.description), json!(description));
    diff(&mut changes, "customer_id", json!(cur.customer_id), json!(customer_id));
    diff(&mut changes, "status", json!(cur.status), json!(status));
    diff(&mut changes, "start_date", json!(cur.start_date), json!(start));
    diff(&mut changes, "due_date", json!(cur.due_date), json!(due));
    diff(&mut changes, "color", json!(cur.color), json!(color));
    diff(&mut changes, "owner_user_id", json!(cur.owner_user_id), json!(owner));
    if !changes.is_empty() {
        let n = sqlx::query(
            "UPDATE projects SET code = $3, name = $4, description = $5, customer_id = $6, status = $7, start_date = $8,
                    due_date = $9, color = $10, owner_user_id = $11, branch_id = $12, department_id = $13
              WHERE id = $1 AND version = $2",
        )
        .bind(id)
        .bind(req.version)
        .bind(&code)
        .bind(&name)
        .bind(&description)
        .bind(customer_id)
        .bind(&status)
        .bind(start)
        .bind(due)
        .bind(&color)
        .bind(owner)
        .bind(branch_id)
        .bind(department_id)
        .execute(ctx.tx.conn())
        .await
        .map_err(code_taken)?
        .rows_affected();
        if n == 0 {
            return Err(stale());
        }
        ctx.audit(&meta, "work.project.updated", "project", id, Value::Object(changes)).await?;
    }
    let p = load(&mut ctx, id).await?;
    let d = detail(&mut ctx, p).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[utoipa::path(delete, path = "/api/v1/projects/{id}", tag = "work", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    responses((status = 204), (status = 403), (status = 404)))]
pub async fn delete(mut ctx: CompanyCtx, meta: ClientMeta, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    let cur = load_visible(&mut ctx, id).await?;
    ctx.principal.require_for(&WORK_PROJECTS_DELETE, &attrs(&cur))?;
    sqlx::query("UPDATE tasks SET deleted_at = now() WHERE project_id = $1 AND deleted_at IS NULL")
        .bind(id)
        .execute(ctx.tx.conn())
        .await?;
    sqlx::query("UPDATE projects SET deleted_at = now() WHERE id = $1").bind(id).execute(ctx.tx.conn()).await?;
    ctx.audit(&meta, "work.project.deleted", "project", id, json!({ "code": cur.code, "name": cur.name })).await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Members and milestones are managed by whoever may edit the project.
async fn require_edit(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<()> {
    let (a, _) = require_project_visible(ctx, id).await?;
    ctx.principal.require_for(&WORK_PROJECTS_EDIT, &a)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct AddMember {
    pub user_id: Uuid,
}

#[utoipa::path(post, path = "/api/v1/projects/{id}/members", tag = "work", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)), request_body = AddMember,
    responses((status = 200, body = Vec<ProjectMember>), (status = 403), (status = 404), (status = 422)))]
pub async fn add_member_route(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<AddMember>,
) -> AppResult<Json<Vec<ProjectMember>>> {
    require_edit(&mut ctx, id).await?;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM project_members WHERE project_id = $1")
        .bind(id)
        .fetch_one(ctx.tx.conn())
        .await?;
    if count >= MAX_MEMBERS {
        return Err(invalid("user_id", "a project can have at most 200 members"));
    }
    if add_member(&mut ctx, id, req.user_id, "user_id").await? {
        ctx.audit(&meta, "work.project.member_added", "project", id, json!({ "user_id": req.user_id })).await?;
    }
    let m = members(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(m))
}

#[utoipa::path(delete, path = "/api/v1/projects/{id}/members/{user_id}", tag = "work", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path), ("user_id" = Uuid, Path)),
    responses((status = 200, body = Vec<ProjectMember>), (status = 403), (status = 404), (status = 409)))]
pub async fn remove_member(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path((id, user_id)): Path<(Uuid, Uuid)>,
) -> AppResult<Json<Vec<ProjectMember>>> {
    require_edit(&mut ctx, id).await?;
    let owner: Option<Uuid> = sqlx::query_scalar("SELECT owner_user_id FROM projects WHERE id = $1")
        .bind(id)
        .fetch_one(ctx.tx.conn())
        .await?;
    if owner == Some(user_id) {
        return Err(AppError::Conflict("the project owner stays a member; change the owner first".into()));
    }
    let n = sqlx::query("DELETE FROM project_members WHERE project_id = $1 AND user_id = $2")
        .bind(id)
        .bind(user_id)
        .execute(ctx.tx.conn())
        .await?
        .rows_affected();
    if n > 0 {
        ctx.audit(&meta, "work.project.member_removed", "project", id, json!({ "user_id": user_id })).await?;
    }
    let m = members(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(m))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateMilestone {
    pub name: String,
    pub due_date: NaiveDate,
}

#[utoipa::path(post, path = "/api/v1/projects/{id}/milestones", tag = "work", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)), request_body = CreateMilestone,
    responses((status = 201, body = Vec<Milestone>), (status = 403), (status = 404), (status = 422)))]
pub async fn create_milestone(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<CreateMilestone>,
) -> AppResult<(StatusCode, Json<Vec<Milestone>>)> {
    require_edit(&mut ctx, id).await?;
    let name = clean_required("name", &req.name, 120)?;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM milestones WHERE project_id = $1")
        .bind(id)
        .fetch_one(ctx.tx.conn())
        .await?;
    if count >= MAX_MILESTONES {
        return Err(invalid("name", "a project can have at most 100 milestones"));
    }
    let mid: Uuid = sqlx::query_scalar(
        "INSERT INTO milestones (company_id, project_id, name, due_date) VALUES ($1, $2, $3, $4) RETURNING id",
    )
    .bind(ctx.company_id())
    .bind(id)
    .bind(&name)
    .bind(req.due_date)
    .fetch_one(ctx.tx.conn())
    .await?;
    ctx.audit(&meta, "work.milestone.created", "milestone", mid, json!({ "project_id": id, "name": name })).await?;
    let list = milestones(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(list)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateMilestone {
    pub version: i32,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub due_date: Option<NaiveDate>,
    #[serde(default)]
    pub completed: Option<bool>,
}

async fn milestone_project(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<(Uuid, i32, String, NaiveDate, bool)> {
    let row: Option<(Uuid, i32, String, NaiveDate, bool)> = sqlx::query_as(
        "SELECT project_id, version, name, due_date, completed_at IS NOT NULL FROM milestones WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(ctx.tx.conn())
    .await?;
    row.ok_or(AppError::NotFound)
}

#[utoipa::path(patch, path = "/api/v1/milestones/{id}", tag = "work", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)), request_body = UpdateMilestone,
    responses((status = 200, body = Vec<Milestone>), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn update_milestone(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<UpdateMilestone>,
) -> AppResult<Json<Vec<Milestone>>> {
    let (project_id, version, cur_name, cur_due, cur_done) = milestone_project(&mut ctx, id).await?;
    require_edit(&mut ctx, project_id).await?;
    if version != req.version {
        return Err(stale());
    }
    let name = match &req.name {
        Some(n) => clean_required("name", n, 120)?,
        None => cur_name,
    };
    let due = req.due_date.unwrap_or(cur_due);
    let done = req.completed.unwrap_or(cur_done);
    sqlx::query(
        "UPDATE milestones SET name = $2, due_date = $3,
                completed_at = CASE WHEN $4 THEN coalesce(completed_at, now()) END
          WHERE id = $1",
    )
    .bind(id)
    .bind(&name)
    .bind(due)
    .bind(done)
    .execute(ctx.tx.conn())
    .await?;
    ctx.audit(
        &meta,
        "work.milestone.updated",
        "milestone",
        id,
        json!({ "name": name, "due_date": due, "completed": done }),
    )
    .await?;
    let list = milestones(&mut ctx, project_id).await?;
    ctx.commit().await?;
    Ok(Json(list))
}

#[utoipa::path(delete, path = "/api/v1/milestones/{id}", tag = "work", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    responses((status = 200, body = Vec<Milestone>), (status = 403), (status = 404)))]
pub async fn delete_milestone(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
) -> AppResult<Json<Vec<Milestone>>> {
    let (project_id, _, name, _, _) = milestone_project(&mut ctx, id).await?;
    require_edit(&mut ctx, project_id).await?;
    // Tasks keep their place in the project; only the grouping goes.
    sqlx::query("UPDATE tasks SET milestone_id = NULL WHERE milestone_id = $1").bind(id).execute(ctx.tx.conn()).await?;
    sqlx::query("DELETE FROM milestones WHERE id = $1").bind(id).execute(ctx.tx.conn()).await?;
    ctx.audit(&meta, "work.milestone.deleted", "milestone", id, json!({ "project_id": project_id, "name": name }))
        .await?;
    let list = milestones(&mut ctx, project_id).await?;
    ctx.commit().await?;
    Ok(Json(list))
}

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct TimelineTask {
    pub id: Uuid,
    pub key: String,
    pub title: String,
    pub status: String,
    pub priority: String,
    pub start_date: Option<NaiveDate>,
    pub due_date: Option<NaiveDate>,
    pub milestone_id: Option<Uuid>,
    pub assignee_user_id: Option<Uuid>,
    pub assignee_name: Option<String>,
    #[serde(skip)]
    pub branch_id: Option<Uuid>,
    #[serde(skip)]
    pub department_id: Option<Uuid>,
    #[serde(skip)]
    pub created_by: Option<Uuid>,
    pub version: i32,
    #[sqlx(skip)]
    pub can_edit: bool,
}

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct Dependency {
    pub task_id: Uuid,
    pub depends_on_id: Uuid,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Timeline {
    pub project: Project,
    pub tasks: Vec<TimelineTask>,
    pub dependencies: Vec<Dependency>,
    pub milestones: Vec<Milestone>,
}

/// Everything a Gantt chart needs: the project's visible tasks with their
/// dates, the dependencies between them and the milestones.
#[utoipa::path(get, path = "/api/v1/projects/{id}/timeline", tag = "work", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    responses((status = 200, body = Timeline), (status = 404)))]
pub async fn timeline(mut ctx: CompanyCtx, Path(id): Path<Uuid>) -> AppResult<Json<Timeline>> {
    let project = load_visible(&mut ctx, id).await?;
    let filter = ctx.principal.decide(&crate::authz::catalog::WORK_TASKS_VIEW).scope_filter(&ctx.principal);
    let mut tasks: Vec<TimelineTask> = sqlx::query_as(&format!(
        "SELECT t.id, $3 || '-' || t.number AS key, t.title, t.status, t.priority, t.start_date, t.due_date,
                t.milestone_id, t.assignee_user_id, coalesce(u.display_name, u.full_name) AS assignee_name, t.version,
                t.branch_id, t.department_id, t.created_by
           FROM tasks t LEFT JOIN users u ON u.id = t.assignee_user_id
          WHERE t.project_id = $4 AND t.deleted_at IS NULL AND {}
          ORDER BY coalesce(t.start_date, t.due_date) NULLS LAST, t.number
          LIMIT 1000",
        super::task_visible(1, 2)
    ))
    .bind(&filter)
    .bind(ctx.user.user_id)
    .bind(&project.code)
    .bind(id)
    .fetch_all(ctx.tx.conn())
    .await?;
    let edit = ctx.principal.decide(&crate::authz::catalog::WORK_TASKS_EDIT);
    let me = ctx.user.user_id;
    for t in &mut tasks {
        let a =
            RecordAttrs { owner_user_id: t.assignee_user_id, branch_id: t.branch_id, department_id: t.department_id };
        t.can_edit = permits_or_involved(&edit, &ctx, &a, project.is_member || t.created_by == Some(me));
    }
    let dependencies: Vec<Dependency> = sqlx::query_as(
        "SELECT d.task_id, d.depends_on_id FROM task_dependencies d JOIN tasks t ON t.id = d.task_id
          WHERE t.project_id = $1 AND t.deleted_at IS NULL",
    )
    .bind(id)
    .fetch_all(ctx.tx.conn())
    .await?;
    let ids: std::collections::HashSet<Uuid> = tasks.iter().map(|t| t.id).collect();
    let dependencies =
        dependencies.into_iter().filter(|d| ids.contains(&d.task_id) && ids.contains(&d.depends_on_id)).collect();
    let milestones = milestones(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(Timeline { project, tasks, dependencies, milestones }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_and_colours_are_normalised() {
        assert_eq!(clean_code(" web2 ").unwrap(), "WEB2");
        assert!(clean_code("2WEB").is_err());
        assert!(clean_code("W").is_err());
        assert!(clean_code("WEB-1").is_err());
        assert_eq!(clean_color(Some("#0F766E")).unwrap().as_deref(), Some("#0f766e"));
        assert!(clean_color(Some("teal")).is_err());
    }
}
