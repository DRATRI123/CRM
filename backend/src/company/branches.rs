//! Branches (offices) of the active company.

use axum::{Json, extract::Path, http::StatusCode};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use utoipa::ToSchema;
use uuid::Uuid;

use super::{CompanyCtx, clean_address, clean_code, clean_email, clean_optional, clean_required, diff, stale};
use crate::{
    auth::{account::valid_timezone, invalid},
    authz::{
        RecordAttrs,
        catalog::{COMPANY_BRANCHES_CREATE, COMPANY_BRANCHES_DELETE, COMPANY_BRANCHES_EDIT, COMPANY_BRANCHES_VIEW},
    },
    error::{AppError, AppResult},
    http::client::ClientMeta,
};

#[derive(Debug, Clone, Serialize, ToSchema, sqlx::FromRow)]
pub struct Branch {
    pub id: Uuid,
    pub name: String,
    pub code: String,
    pub is_headquarters: bool,
    pub email: Option<String>,
    pub phone: Option<String>,
    /// Overrides the company timezone when set.
    pub timezone: Option<String>,
    #[schema(value_type = Object)]
    pub address: Value,
    /// `active` or `inactive`.
    pub status: String,
    /// Active members whose home branch this is.
    pub member_count: i64,
    pub department_count: i64,
    pub created_at: DateTime<Utc>,
    pub version: i32,
}

const SELECT: &str = "SELECT b.id, b.name, b.code, b.is_headquarters, b.email, b.phone, b.timezone, b.address,
        b.status, b.created_at, b.version,
        (SELECT count(*) FROM company_memberships m WHERE m.branch_id = b.id AND m.status = 'active') AS member_count,
        (SELECT count(*) FROM departments d WHERE d.branch_id = b.id AND d.deleted_at IS NULL) AS department_count
   FROM branches b";

fn attrs(id: Uuid) -> RecordAttrs {
    RecordAttrs { owner_user_id: None, branch_id: Some(id), department_id: None }
}

async fn load(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<Branch> {
    sqlx::query_as(&format!("{SELECT} WHERE b.id = $1 AND b.deleted_at IS NULL"))
        .bind(id)
        .fetch_optional(ctx.tx.conn())
        .await?
        .ok_or(AppError::NotFound)
}

/// Branches the caller may see, headquarters first.
#[utoipa::path(get, path = "/api/v1/branches", tag = "organisation", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 200, body = Vec<Branch>), (status = 403)))]
pub async fn list(mut ctx: CompanyCtx) -> AppResult<Json<Vec<Branch>>> {
    ctx.principal.require(&COMPANY_BRANCHES_VIEW)?;
    let filter = ctx.principal.decide(&COMPANY_BRANCHES_VIEW).scope_filter(&ctx.principal);
    let rows = sqlx::query_as(&format!(
        "{SELECT} WHERE b.deleted_at IS NULL AND app_scope_permits($1, NULL, b.id, NULL)
          ORDER BY b.is_headquarters DESC, b.name"
    ))
    .bind(filter)
    .fetch_all(ctx.tx.conn())
    .await?;
    ctx.commit().await?;
    Ok(Json(rows))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct BranchInput {
    /// Required for PATCH (optimistic concurrency); ignored on create.
    pub version: Option<i32>,
    pub name: Option<String>,
    pub code: Option<String>,
    pub email: Option<String>,
    pub phone: Option<String>,
    /// `""` clears it (use the company timezone).
    pub timezone: Option<String>,
    #[schema(value_type = Option<Object>)]
    pub address: Option<Value>,
    /// `active` or `inactive`.
    pub status: Option<String>,
    /// Setting `true` moves the headquarters flag here.
    pub is_headquarters: Option<bool>,
}

struct Clean {
    name: String,
    code: String,
    email: Option<String>,
    phone: Option<String>,
    timezone: Option<String>,
    address: Value,
    status: String,
}

fn apply(base: Clean, req: &BranchInput) -> AppResult<Clean> {
    let mut c = base;
    if let Some(v) = &req.name {
        c.name = clean_required("name", v, 200)?;
    }
    if let Some(v) = &req.code {
        c.code = clean_code("code", v)?;
    }
    if let Some(v) = &req.email {
        c.email = clean_email("email", v)?;
    }
    if let Some(v) = &req.phone {
        c.phone = clean_optional("phone", v, 40)?;
    }
    if let Some(v) = &req.timezone {
        c.timezone = clean_optional("timezone", v, 64)?;
        if let Some(tz) = &c.timezone
            && !valid_timezone(tz)
        {
            return Err(invalid("timezone", "is not a valid time zone"));
        }
    }
    if let Some(v) = &req.address {
        c.address = clean_address(v)?;
    }
    if let Some(v) = &req.status {
        if v != "active" && v != "inactive" {
            return Err(invalid("status", "must be active or inactive"));
        }
        c.status = v.clone();
    }
    Ok(c)
}

fn code_taken(e: AppError) -> AppError {
    match &e {
        AppError::Database(db) if db.as_database_error().is_some_and(|d| d.code().as_deref() == Some("23505")) => {
            invalid("code", "is already used by another branch")
        }
        _ => e,
    }
}

/// Create a branch.
#[utoipa::path(post, path = "/api/v1/branches", tag = "organisation", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    request_body = BranchInput,
    responses((status = 201, body = Branch), (status = 403), (status = 422)))]
pub async fn create(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Json(req): Json<BranchInput>,
) -> AppResult<(StatusCode, Json<Branch>)> {
    // A new branch is outside every branch-limited grant: only company-wide grants may create one.
    ctx.principal.require_for(&COMPANY_BRANCHES_CREATE, &RecordAttrs::default())?;
    if req.name.is_none() {
        return Err(invalid("name", "is required"));
    }
    if req.code.is_none() {
        return Err(invalid("code", "is required"));
    }
    let blank = Clean {
        name: String::new(),
        code: String::new(),
        email: None,
        phone: None,
        timezone: None,
        address: json!({}),
        status: "active".into(),
    };
    let c = apply(blank, &req)?;
    let id = Uuid::now_v7();
    let company_id = ctx.company_id();
    if req.is_headquarters == Some(true) {
        sqlx::query("UPDATE branches SET is_headquarters = false WHERE is_headquarters AND deleted_at IS NULL")
            .execute(ctx.tx.conn())
            .await?;
    }
    sqlx::query(
        "INSERT INTO branches (id, company_id, name, code, email, phone, timezone, address, status, is_headquarters)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
    )
    .bind(id)
    .bind(company_id)
    .bind(&c.name)
    .bind(&c.code)
    .bind(&c.email)
    .bind(&c.phone)
    .bind(&c.timezone)
    .bind(&c.address)
    .bind(&c.status)
    .bind(req.is_headquarters == Some(true))
    .execute(ctx.tx.conn())
    .await
    .map_err(|e| code_taken(e.into()))?;
    ctx.audit(&meta, "company.branch.created", "branch", id, json!({ "name": c.name, "code": c.code })).await?;
    let b = load(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(b)))
}

/// Edit a branch.
#[utoipa::path(patch, path = "/api/v1/branches/{id}", tag = "organisation", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    request_body = BranchInput,
    responses((status = 200, body = Branch), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn update(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<BranchInput>,
) -> AppResult<Json<Branch>> {
    ctx.principal.require(&COMPANY_BRANCHES_EDIT)?;
    let cur = load(&mut ctx, id).await?;
    ctx.principal.require_for(&COMPANY_BRANCHES_EDIT, &attrs(id))?;
    let version = req.version.ok_or_else(|| invalid("version", "is required"))?;
    if version != cur.version {
        return Err(stale());
    }
    let base = Clean {
        name: cur.name.clone(),
        code: cur.code.clone(),
        email: cur.email.clone(),
        phone: cur.phone.clone(),
        timezone: cur.timezone.clone(),
        address: cur.address.clone(),
        status: cur.status.clone(),
    };
    let c = apply(base, &req)?;
    let make_hq = match req.is_headquarters {
        Some(true) if !cur.is_headquarters => {
            // Moving the headquarters touches two branches; require company-wide edit rights.
            ctx.principal.require_for(&COMPANY_BRANCHES_EDIT, &RecordAttrs::default())?;
            sqlx::query("UPDATE branches SET is_headquarters = false WHERE is_headquarters AND deleted_at IS NULL")
                .execute(ctx.tx.conn())
                .await?;
            true
        }
        Some(false) if cur.is_headquarters => {
            return Err(invalid("is_headquarters", "mark another branch as headquarters instead"));
        }
        _ => cur.is_headquarters,
    };
    if cur.is_headquarters && c.status == "inactive" {
        return Err(invalid("status", "the headquarters cannot be inactive"));
    }
    let done = sqlx::query(
        "UPDATE branches SET name = $2, code = $3, email = $4, phone = $5, timezone = $6, address = $7,
                status = $8, is_headquarters = $9
          WHERE id = $1 AND version = $10 AND deleted_at IS NULL",
    )
    .bind(id)
    .bind(&c.name)
    .bind(&c.code)
    .bind(&c.email)
    .bind(&c.phone)
    .bind(&c.timezone)
    .bind(&c.address)
    .bind(&c.status)
    .bind(make_hq)
    .bind(version)
    .execute(ctx.tx.conn())
    .await
    .map_err(|e| code_taken(e.into()))?;
    if done.rows_affected() == 0 {
        return Err(stale());
    }
    let mut changes = Map::new();
    diff(&mut changes, "name", json!(cur.name), json!(c.name));
    diff(&mut changes, "code", json!(cur.code), json!(c.code));
    diff(&mut changes, "email", json!(cur.email), json!(c.email));
    diff(&mut changes, "phone", json!(cur.phone), json!(c.phone));
    diff(&mut changes, "timezone", json!(cur.timezone), json!(c.timezone));
    diff(&mut changes, "address", cur.address.clone(), c.address.clone());
    diff(&mut changes, "status", json!(cur.status), json!(c.status));
    diff(&mut changes, "is_headquarters", json!(cur.is_headquarters), json!(make_hq));
    if !changes.is_empty() {
        ctx.audit(&meta, "company.branch.updated", "branch", id, Value::Object(changes)).await?;
    }
    let b = load(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(b))
}

/// Delete a branch that has no members or departments left. The headquarters cannot be deleted.
#[utoipa::path(delete, path = "/api/v1/branches/{id}", tag = "organisation", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    responses((status = 204), (status = 403), (status = 404), (status = 409)))]
pub async fn delete(mut ctx: CompanyCtx, meta: ClientMeta, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    ctx.principal.require(&COMPANY_BRANCHES_DELETE)?;
    let cur = load(&mut ctx, id).await?;
    ctx.principal.require_for(&COMPANY_BRANCHES_DELETE, &attrs(id))?;
    if cur.is_headquarters {
        return Err(AppError::Conflict(
            "the headquarters cannot be deleted; mark another branch as headquarters first".into(),
        ));
    }
    let in_use: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM company_memberships WHERE branch_id = $1 AND status IN ('active', 'suspended'))
             OR EXISTS (SELECT 1 FROM departments WHERE branch_id = $1 AND deleted_at IS NULL)",
    )
    .bind(id)
    .fetch_one(ctx.tx.conn())
    .await?;
    if in_use {
        return Err(AppError::Conflict(
            "move this branch's members and departments elsewhere before deleting it".into(),
        ));
    }
    // Grants limited to this branch and invitations into it die with it.
    sqlx::query("DELETE FROM membership_roles WHERE branch_id = $1").bind(id).execute(ctx.tx.conn()).await?;
    sqlx::query(
        "UPDATE company_invitations SET status = 'revoked', revoked_at = now() WHERE branch_id = $1 AND status = 'pending'",
    )
    .bind(id)
    .execute(ctx.tx.conn())
    .await?;
    sqlx::query("UPDATE branches SET deleted_at = now(), status = 'inactive' WHERE id = $1")
        .bind(id)
        .execute(ctx.tx.conn())
        .await?;
    ctx.audit(&meta, "company.branch.deleted", "branch", id, json!({ "name": cur.name, "code": cur.code })).await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
