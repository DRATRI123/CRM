//! Lead sources: where leads come from (website, referral, walk-in …).

use axum::{Json, extract::Path, http::StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    auth::invalid,
    authz::catalog::CRM_SOURCES_MANAGE,
    company::{CompanyCtx, clean_required},
    error::{AppError, AppResult},
    hr::is_unique_violation,
    http::client::ClientMeta,
};

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct LeadSource {
    pub id: Uuid,
    pub name: String,
    pub is_active: bool,
    pub sort_order: i32,
    /// Live leads that name this source.
    pub lead_count: i64,
}

const SELECT: &str = "SELECT s.id, s.name, s.is_active, s.sort_order,
        (SELECT count(*) FROM leads l WHERE l.source_id = s.id AND l.deleted_at IS NULL) AS lead_count
   FROM lead_sources s";

/// Every lead source (any member may read them, for forms and filters).
#[utoipa::path(get, path = "/api/v1/lead-sources", tag = "crm", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 200, body = Vec<LeadSource>)))]
pub async fn list(mut ctx: CompanyCtx) -> AppResult<Json<Vec<LeadSource>>> {
    let rows = sqlx::query_as(&format!("{SELECT} ORDER BY s.sort_order, s.name")).fetch_all(ctx.tx.conn()).await?;
    ctx.commit().await?;
    Ok(Json(rows))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SourceInput {
    pub name: String,
    #[serde(default = "yes")]
    pub is_active: bool,
}

fn yes() -> bool {
    true
}

fn name_taken(e: &sqlx::Error) -> Option<AppError> {
    is_unique_violation(e).then(|| invalid("name", "a source with this name already exists"))
}

#[utoipa::path(post, path = "/api/v1/lead-sources", tag = "crm", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")), request_body = SourceInput,
    responses((status = 201, body = LeadSource), (status = 403), (status = 422)))]
pub async fn create(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Json(req): Json<SourceInput>,
) -> AppResult<(StatusCode, Json<LeadSource>)> {
    ctx.principal.require(&CRM_SOURCES_MANAGE)?;
    let name = clean_required("name", &req.name, 80)?;
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO lead_sources (company_id, name, is_active, sort_order)
         VALUES ($1, $2, $3, (SELECT coalesce(max(sort_order), 0) + 1 FROM lead_sources)) RETURNING id",
    )
    .bind(ctx.company_id())
    .bind(&name)
    .bind(req.is_active)
    .fetch_one(ctx.tx.conn())
    .await
    .map_err(|e| name_taken(&e).unwrap_or(e.into()))?;
    ctx.audit(&meta, "crm.source.created", "lead_source", id, json!({ "name": name })).await?;
    let row: LeadSource =
        sqlx::query_as(&format!("{SELECT} WHERE s.id = $1")).bind(id).fetch_one(ctx.tx.conn()).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(row)))
}

#[utoipa::path(patch, path = "/api/v1/lead-sources/{id}", tag = "crm", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)), request_body = SourceInput,
    responses((status = 200, body = LeadSource), (status = 403), (status = 404), (status = 422)))]
pub async fn update(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<SourceInput>,
) -> AppResult<Json<LeadSource>> {
    ctx.principal.require(&CRM_SOURCES_MANAGE)?;
    let name = clean_required("name", &req.name, 80)?;
    let before: Option<(String, bool)> =
        sqlx::query_as("SELECT name, is_active FROM lead_sources WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(ctx.tx.conn())
            .await?;
    let (old_name, old_active) = before.ok_or(AppError::NotFound)?;
    sqlx::query("UPDATE lead_sources SET name = $2, is_active = $3 WHERE id = $1")
        .bind(id)
        .bind(&name)
        .bind(req.is_active)
        .execute(ctx.tx.conn())
        .await
        .map_err(|e| name_taken(&e).unwrap_or(e.into()))?;
    ctx.audit(
        &meta,
        "crm.source.updated",
        "lead_source",
        id,
        json!({ "name": { "from": old_name, "to": name }, "is_active": { "from": old_active, "to": req.is_active } }),
    )
    .await?;
    let row: LeadSource =
        sqlx::query_as(&format!("{SELECT} WHERE s.id = $1")).bind(id).fetch_one(ctx.tx.conn()).await?;
    ctx.commit().await?;
    Ok(Json(row))
}

/// Delete a source no lead or customer refers to (deactivate it otherwise).
#[utoipa::path(delete, path = "/api/v1/lead-sources/{id}", tag = "crm", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    responses((status = 204), (status = 403), (status = 404), (status = 409)))]
pub async fn delete(mut ctx: CompanyCtx, meta: ClientMeta, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    ctx.principal.require(&CRM_SOURCES_MANAGE)?;
    let used: Option<bool> = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM leads WHERE source_id = s.id) OR EXISTS (SELECT 1 FROM customers WHERE source_id = s.id)
           FROM lead_sources s WHERE s.id = $1",
    )
    .bind(id)
    .fetch_optional(ctx.tx.conn())
    .await?;
    match used {
        None => return Err(AppError::NotFound),
        Some(true) => {
            return Err(AppError::Conflict("this source is used by leads or customers; deactivate it instead".into()));
        }
        Some(false) => {}
    }
    let name: String = sqlx::query_scalar("DELETE FROM lead_sources WHERE id = $1 RETURNING name")
        .bind(id)
        .fetch_one(ctx.tx.conn())
        .await?;
    ctx.audit(&meta, "crm.source.deleted", "lead_source", id, json!({ "name": name })).await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
