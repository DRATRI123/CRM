//! Departments of the active company: optional branch, unlimited nesting.

use axum::{Json, extract::Path, http::StatusCode};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use utoipa::ToSchema;
use uuid::Uuid;

use super::{CompanyCtx, clean_code, clean_required, diff, nullable, stale};
use crate::{
    auth::invalid,
    authz::{
        RecordAttrs,
        catalog::{
            COMPANY_DEPARTMENTS_CREATE, COMPANY_DEPARTMENTS_DELETE, COMPANY_DEPARTMENTS_EDIT, COMPANY_DEPARTMENTS_VIEW,
        },
    },
    error::{AppError, AppResult},
    http::client::ClientMeta,
};

#[derive(Debug, Clone, Serialize, ToSchema, sqlx::FromRow)]
pub struct Department {
    pub id: Uuid,
    pub name: String,
    pub code: String,
    /// `null` = company-wide department.
    pub branch_id: Option<Uuid>,
    pub branch_name: Option<String>,
    pub parent_id: Option<Uuid>,
    pub member_count: i64,
    pub created_at: DateTime<Utc>,
    pub version: i32,
}

const SELECT: &str = "SELECT d.id, d.name, d.code, d.branch_id, b.name AS branch_name, d.parent_id, d.created_at, d.version,
        (SELECT count(*) FROM company_memberships m WHERE m.department_id = d.id AND m.status = 'active') AS member_count
   FROM departments d LEFT JOIN branches b ON b.id = d.branch_id";

fn attrs(d: &Department) -> RecordAttrs {
    RecordAttrs { owner_user_id: None, branch_id: d.branch_id, department_id: Some(d.id) }
}

async fn load(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<Department> {
    sqlx::query_as(&format!("{SELECT} WHERE d.id = $1 AND d.deleted_at IS NULL"))
        .bind(id)
        .fetch_optional(ctx.tx.conn())
        .await?
        .ok_or(AppError::NotFound)
}

/// Departments the caller may see, ordered by name (the client builds the tree from `parent_id`).
#[utoipa::path(get, path = "/api/v1/departments", tag = "organisation", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 200, body = Vec<Department>), (status = 403)))]
pub async fn list(mut ctx: CompanyCtx) -> AppResult<Json<Vec<Department>>> {
    ctx.principal.require(&COMPANY_DEPARTMENTS_VIEW)?;
    let filter = ctx.principal.decide(&COMPANY_DEPARTMENTS_VIEW).scope_filter(&ctx.principal);
    let rows = sqlx::query_as(&format!(
        "{SELECT} WHERE d.deleted_at IS NULL AND app_scope_permits($1, NULL, d.branch_id, d.id) ORDER BY d.name"
    ))
    .bind(filter)
    .fetch_all(ctx.tx.conn())
    .await?;
    ctx.commit().await?;
    Ok(Json(rows))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct DepartmentInput {
    /// Required for PATCH; ignored on create.
    pub version: Option<i32>,
    pub name: Option<String>,
    pub code: Option<String>,
    /// `null` makes it company-wide.
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<Uuid>, nullable)]
    pub branch_id: Option<Option<Uuid>>,
    /// `null` makes it top-level.
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<Uuid>, nullable)]
    pub parent_id: Option<Option<Uuid>>,
}

async fn check_branch(ctx: &mut CompanyCtx, branch: Option<Uuid>) -> AppResult<()> {
    if let Some(b) = branch {
        let ok: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM branches WHERE id = $1 AND deleted_at IS NULL)")
                .bind(b)
                .fetch_one(ctx.tx.conn())
                .await?;
        if !ok {
            return Err(invalid("branch_id", "is not a branch of this company"));
        }
    }
    Ok(())
}

/// The parent must exist and (on edit) must not be the department itself or one of its descendants.
async fn check_parent(ctx: &mut CompanyCtx, id: Option<Uuid>, parent: Option<Uuid>) -> AppResult<()> {
    let Some(p) = parent else { return Ok(()) };
    let ok: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM departments WHERE id = $1 AND deleted_at IS NULL)")
        .bind(p)
        .fetch_one(ctx.tx.conn())
        .await?;
    if !ok {
        return Err(invalid("parent_id", "is not a department of this company"));
    }
    if let Some(id) = id {
        let cycle: bool = sqlx::query_scalar(
            "WITH RECURSIVE sub AS (
                 SELECT id FROM departments WHERE id = $1
                 UNION SELECT d.id FROM departments d JOIN sub ON d.parent_id = sub.id
             )
             SELECT EXISTS (SELECT 1 FROM sub WHERE id = $2)",
        )
        .bind(id)
        .bind(p)
        .fetch_one(ctx.tx.conn())
        .await?;
        if cycle {
            return Err(invalid("parent_id", "cannot be this department or one inside it"));
        }
    }
    Ok(())
}

fn code_taken(e: sqlx::Error) -> AppError {
    if e.as_database_error().is_some_and(|d| d.code().as_deref() == Some("23505")) {
        invalid("code", "is already used by another department")
    } else {
        e.into()
    }
}

/// Create a department.
#[utoipa::path(post, path = "/api/v1/departments", tag = "organisation", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    request_body = DepartmentInput,
    responses((status = 201, body = Department), (status = 403), (status = 422)))]
pub async fn create(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Json(req): Json<DepartmentInput>,
) -> AppResult<(StatusCode, Json<Department>)> {
    ctx.principal.require(&COMPANY_DEPARTMENTS_CREATE)?;
    let name = clean_required("name", req.name.as_deref().unwrap_or(""), 200)?;
    let code = clean_code("code", req.code.as_deref().unwrap_or(""))?;
    let branch_id = req.branch_id.flatten();
    let parent_id = req.parent_id.flatten();
    // A department-limited grant may add sub-departments under its own department.
    ctx.principal.require_for(
        &COMPANY_DEPARTMENTS_CREATE,
        &RecordAttrs { owner_user_id: None, branch_id, department_id: parent_id },
    )?;
    check_branch(&mut ctx, branch_id).await?;
    check_parent(&mut ctx, None, parent_id).await?;
    let id = Uuid::now_v7();
    let company_id = ctx.company_id();
    sqlx::query(
        "INSERT INTO departments (id, company_id, branch_id, parent_id, name, code) VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(id)
    .bind(company_id)
    .bind(branch_id)
    .bind(parent_id)
    .bind(&name)
    .bind(&code)
    .execute(ctx.tx.conn())
    .await
    .map_err(code_taken)?;
    ctx.audit(&meta, "company.department.created", "department", id, json!({ "name": name, "code": code })).await?;
    let d = load(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(d)))
}

/// Edit a department (rename, move to another branch or parent).
#[utoipa::path(patch, path = "/api/v1/departments/{id}", tag = "organisation", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    request_body = DepartmentInput,
    responses((status = 200, body = Department), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn update(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<DepartmentInput>,
) -> AppResult<Json<Department>> {
    ctx.principal.require(&COMPANY_DEPARTMENTS_EDIT)?;
    let cur = load(&mut ctx, id).await?;
    ctx.principal.require_for(&COMPANY_DEPARTMENTS_EDIT, &attrs(&cur))?;
    let version = req.version.ok_or_else(|| invalid("version", "is required"))?;
    if version != cur.version {
        return Err(stale());
    }
    let name = match &req.name {
        Some(v) => clean_required("name", v, 200)?,
        None => cur.name.clone(),
    };
    let code = match &req.code {
        Some(v) => clean_code("code", v)?,
        None => cur.code.clone(),
    };
    let branch_id = req.branch_id.unwrap_or(cur.branch_id);
    let parent_id = req.parent_id.unwrap_or(cur.parent_id);
    if branch_id != cur.branch_id {
        // Moving it must also be allowed where it lands.
        ctx.principal.require_for(
            &COMPANY_DEPARTMENTS_EDIT,
            &RecordAttrs { owner_user_id: None, branch_id, department_id: Some(id) },
        )?;
        check_branch(&mut ctx, branch_id).await?;
    }
    if parent_id != cur.parent_id {
        check_parent(&mut ctx, Some(id), parent_id).await?;
    }
    let done = sqlx::query(
        "UPDATE departments SET name = $2, code = $3, branch_id = $4, parent_id = $5
          WHERE id = $1 AND version = $6 AND deleted_at IS NULL",
    )
    .bind(id)
    .bind(&name)
    .bind(&code)
    .bind(branch_id)
    .bind(parent_id)
    .bind(version)
    .execute(ctx.tx.conn())
    .await
    .map_err(code_taken)?;
    if done.rows_affected() == 0 {
        return Err(stale());
    }
    let mut changes = Map::new();
    diff(&mut changes, "name", json!(cur.name), json!(name));
    diff(&mut changes, "code", json!(cur.code), json!(code));
    diff(&mut changes, "branch_id", json!(cur.branch_id), json!(branch_id));
    diff(&mut changes, "parent_id", json!(cur.parent_id), json!(parent_id));
    if !changes.is_empty() {
        ctx.audit(&meta, "company.department.updated", "department", id, Value::Object(changes)).await?;
    }
    let d = load(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

/// Delete a department with no sub-departments or members.
#[utoipa::path(delete, path = "/api/v1/departments/{id}", tag = "organisation", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    responses((status = 204), (status = 403), (status = 404), (status = 409)))]
pub async fn delete(mut ctx: CompanyCtx, meta: ClientMeta, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    ctx.principal.require(&COMPANY_DEPARTMENTS_DELETE)?;
    let cur = load(&mut ctx, id).await?;
    ctx.principal.require_for(&COMPANY_DEPARTMENTS_DELETE, &attrs(&cur))?;
    let in_use: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM departments WHERE parent_id = $1 AND deleted_at IS NULL)
             OR EXISTS (SELECT 1 FROM company_memberships WHERE department_id = $1 AND status IN ('active', 'suspended'))",
    )
    .bind(id)
    .fetch_one(ctx.tx.conn())
    .await?;
    if in_use {
        return Err(AppError::Conflict("move this department's members and sub-departments before deleting it".into()));
    }
    sqlx::query("DELETE FROM membership_roles WHERE department_id = $1").bind(id).execute(ctx.tx.conn()).await?;
    sqlx::query(
        "UPDATE company_invitations SET status = 'revoked', revoked_at = now() WHERE department_id = $1 AND status = 'pending'",
    )
    .bind(id)
    .execute(ctx.tx.conn())
    .await?;
    sqlx::query("UPDATE departments SET deleted_at = now() WHERE id = $1").bind(id).execute(ctx.tx.conn()).await?;
    ctx.audit(&meta, "company.department.deleted", "department", id, json!({ "name": cur.name, "code": cur.code }))
        .await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
