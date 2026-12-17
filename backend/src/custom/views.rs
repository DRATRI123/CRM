//! Saved views of a module's records: columns, filters, sort and
//! conditional formatting. Private to their owner unless shared.

use axum::{Json, extract::Path, http::StatusCode};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;
use uuid::Uuid;

use super::{Condition, Field, OPS, load_fields, load_user_module, records};
use crate::{
    auth::invalid,
    authz::catalog::{CUSTOM_RECORDS_VIEW, CUSTOM_VIEWS_SHARE},
    company::{CompanyCtx, clean_required, stale},
    error::{AppError, AppResult},
    http::client::ClientMeta,
};

const MAX_VIEWS_PER_PERSON: i64 = 30;
pub const TONES: [&str; 5] = ["green", "amber", "red", "blue", "gray"];

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, PartialEq)]
pub struct SortSpec {
    pub field: String,
    /// `asc` or `desc`.
    pub dir: String,
}

/// Highlight a cell (or the whole row) when its condition holds.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, PartialEq)]
pub struct FormatRule {
    pub field: String,
    pub op: String,
    #[serde(default)]
    pub value: Value,
    /// `green`, `amber`, `red`, `blue` or `gray`.
    pub tone: String,
    #[serde(default)]
    pub whole_row: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema, PartialEq)]
#[serde(default)]
pub struct ViewConfig {
    /// Column keys in order; empty shows the module's first fields.
    pub columns: Vec<String>,
    pub filters: Vec<Condition>,
    pub sort: Option<SortSpec>,
    pub formatting: Vec<FormatRule>,
}

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct View {
    pub id: Uuid,
    pub module_id: Uuid,
    pub name: String,
    pub owner_user_id: Uuid,
    pub owner_name: String,
    pub is_shared: bool,
    #[schema(value_type = ViewConfig)]
    pub config: Value,
    pub position: i32,
    pub updated_at: DateTime<Utc>,
    pub version: i32,
    #[sqlx(skip)]
    pub can_edit: bool,
}

const SELECT: &str =
    "SELECT v.id, v.module_id, v.name, v.owner_user_id, coalesce(u.display_name, u.full_name) AS owner_name,
        v.is_shared, v.config, v.position, v.updated_at, v.version
   FROM custom_views v JOIN users u ON u.id = v.owner_user_id";

fn clean_config(fields: &[Field], raw: &Value) -> AppResult<Value> {
    let c: ViewConfig = serde_json::from_value(raw.clone()).map_err(|_| invalid("config", "is not a valid view"))?;
    if c.columns.len() > 30 {
        return Err(invalid("config.columns", "show at most 30 columns"));
    }
    let mut cols: Vec<String> = Vec::new();
    for k in c.columns {
        if !records::is_column(fields, &k) {
            return Err(invalid("config.columns", &format!("`{k}` is not a column of this module")));
        }
        if !cols.contains(&k) {
            cols.push(k);
        }
    }
    if c.filters.len() > 20 {
        return Err(invalid("config.filters", "use at most 20 filters"));
    }
    records::check_filters(fields, &c.filters).map_err(|e| invalid("config.filters", &e))?;
    if let Some(s) = &c.sort {
        if !records::is_column(fields, &s.field) {
            return Err(invalid("config.sort", "is not a column of this module"));
        }
        if s.dir != "asc" && s.dir != "desc" {
            return Err(invalid("config.sort", "direction must be asc or desc"));
        }
    }
    if c.formatting.len() > 20 {
        return Err(invalid("config.formatting", "use at most 20 rules"));
    }
    for r in &c.formatting {
        if !records::is_column(fields, &r.field) {
            return Err(invalid("config.formatting", &format!("`{}` is not a column of this module", r.field)));
        }
        if !OPS.contains(&r.op.as_str()) {
            return Err(invalid("config.formatting", "unknown comparison"));
        }
        if !TONES.contains(&r.tone.as_str()) {
            return Err(invalid("config.formatting", "unknown colour"));
        }
    }
    let out = ViewConfig { columns: cols, filters: c.filters, sort: c.sort, formatting: c.formatting };
    Ok(serde_json::to_value(out).unwrap_or_else(|_| json!({})))
}

fn annotate(ctx: &CompanyCtx, v: &mut View) {
    v.can_edit =
        v.owner_user_id == ctx.user.user_id || (v.is_shared && ctx.principal.decide(&CUSTOM_VIEWS_SHARE).is_allowed());
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ViewList {
    pub data: Vec<View>,
    pub can_share: bool,
}

/// My views and the shared ones.
#[utoipa::path(get, path = "/api/v1/custom/modules/{key}/views", tag = "custom", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("key" = String, Path, description = "Module key or id")),
    responses((status = 200, body = ViewList), (status = 403), (status = 404)))]
pub async fn list(mut ctx: CompanyCtx, Path(key): Path<String>) -> AppResult<Json<ViewList>> {
    ctx.principal.require(&CUSTOM_RECORDS_VIEW)?;
    let m = load_user_module(&mut ctx, &key).await?;
    let mut data: Vec<View> = sqlx::query_as(&format!(
        "{SELECT} WHERE v.module_id = $1 AND (v.is_shared OR v.owner_user_id = $2)
          ORDER BY v.is_shared DESC, v.position, lower(v.name)"
    ))
    .bind(m.id)
    .bind(ctx.user.user_id)
    .fetch_all(ctx.tx.conn())
    .await?;
    for v in &mut data {
        annotate(&ctx, v);
    }
    let can_share = ctx.principal.decide(&CUSTOM_VIEWS_SHARE).is_allowed();
    ctx.commit().await?;
    Ok(Json(ViewList { data, can_share }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ViewInput {
    pub name: String,
    #[serde(default)]
    pub is_shared: bool,
    #[schema(value_type = ViewConfig)]
    pub config: Value,
}

async fn load(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<View> {
    let mut v: View = sqlx::query_as(&format!("{SELECT} WHERE v.id = $1 AND (v.is_shared OR v.owner_user_id = $2)"))
        .bind(id)
        .bind(ctx.user.user_id)
        .fetch_optional(ctx.tx.conn())
        .await?
        .ok_or(AppError::NotFound)?;
    annotate(ctx, &mut v);
    Ok(v)
}

#[utoipa::path(post, path = "/api/v1/custom/modules/{key}/views", tag = "custom", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("key" = String, Path, description = "Module key or id")),
    request_body = ViewInput,
    responses((status = 201, body = View), (status = 403), (status = 404), (status = 422)))]
pub async fn create(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(key): Path<String>,
    Json(req): Json<ViewInput>,
) -> AppResult<(StatusCode, Json<View>)> {
    ctx.principal.require(&CUSTOM_RECORDS_VIEW)?;
    if req.is_shared {
        ctx.principal.require(&CUSTOM_VIEWS_SHARE)?;
    }
    let m = load_user_module(&mut ctx, &key).await?;
    let fields = load_fields(&mut ctx, m.id, false).await?;
    let name = clean_required("name", &req.name, 60)?;
    let config = clean_config(&fields, &req.config)?;
    let me = ctx.user.user_id;
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM custom_views WHERE module_id = $1 AND owner_user_id = $2")
            .bind(m.id)
            .bind(me)
            .fetch_one(ctx.tx.conn())
            .await?;
    if count >= MAX_VIEWS_PER_PERSON {
        return Err(invalid("name", "you can save at most 30 views per module"));
    }
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO custom_views (company_id, module_id, name, owner_user_id, is_shared, config, position)
         VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id",
    )
    .bind(ctx.company_id())
    .bind(m.id)
    .bind(&name)
    .bind(me)
    .bind(req.is_shared)
    .bind(&config)
    .bind(i32::try_from(count).unwrap_or(0) + 1)
    .fetch_one(ctx.tx.conn())
    .await?;
    ctx.audit(
        &meta,
        "custom.view.created",
        "custom_view",
        id,
        json!({ "module": m.key, "name": name, "shared": req.is_shared }),
    )
    .await?;
    let v = load(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(v)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateView {
    pub version: i32,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub is_shared: Option<bool>,
    #[serde(default)]
    #[schema(value_type = Option<ViewConfig>)]
    pub config: Option<Value>,
}

#[utoipa::path(patch, path = "/api/v1/custom/views/{id}", tag = "custom", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path, description = "View id")),
    request_body = UpdateView,
    responses((status = 200, body = View), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn update(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<UpdateView>,
) -> AppResult<Json<View>> {
    ctx.principal.require(&CUSTOM_RECORDS_VIEW)?;
    let cur = load(&mut ctx, id).await?;
    if !cur.can_edit {
        return Err(AppError::Forbidden("only the owner can change this view".into()));
    }
    if cur.version != req.version {
        return Err(stale());
    }
    let shared = req.is_shared.unwrap_or(cur.is_shared);
    if shared != cur.is_shared {
        ctx.principal.require(&CUSTOM_VIEWS_SHARE)?;
    }
    let name = match &req.name {
        Some(n) => clean_required("name", n, 60)?,
        None => cur.name.clone(),
    };
    let config = match &req.config {
        Some(c) => {
            let fields = load_fields(&mut ctx, cur.module_id, false).await?;
            clean_config(&fields, c)?
        }
        None => cur.config.clone(),
    };
    let n =
        sqlx::query("UPDATE custom_views SET name = $3, is_shared = $4, config = $5 WHERE id = $1 AND version = $2")
            .bind(id)
            .bind(req.version)
            .bind(&name)
            .bind(shared)
            .bind(&config)
            .execute(ctx.tx.conn())
            .await?
            .rows_affected();
    if n == 0 {
        return Err(stale());
    }
    ctx.audit(&meta, "custom.view.updated", "custom_view", id, json!({ "name": name, "shared": shared })).await?;
    let v = load(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(v))
}

#[utoipa::path(delete, path = "/api/v1/custom/views/{id}", tag = "custom", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path, description = "View id")),
    responses((status = 204), (status = 403), (status = 404)))]
pub async fn delete(mut ctx: CompanyCtx, meta: ClientMeta, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    ctx.principal.require(&CUSTOM_RECORDS_VIEW)?;
    let v = load(&mut ctx, id).await?;
    if !v.can_edit {
        return Err(AppError::Forbidden("only the owner can delete this view".into()));
    }
    sqlx::query("DELETE FROM custom_views WHERE id = $1").bind(id).execute(ctx.tx.conn()).await?;
    ctx.audit(&meta, "custom.view.deleted", "custom_view", id, json!({ "name": v.name })).await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
