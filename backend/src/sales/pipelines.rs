//! Pipelines and their stages. Every pipeline keeps at least one open, one
//! won and one lost stage so any opportunity can always be closed.

use axum::{Json, extract::Path, http::StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    auth::invalid,
    authz::catalog::{SALES_OPPORTUNITIES_VIEW, SALES_PIPELINES_MANAGE},
    company::{CompanyCtx, clean_required, diff, stale},
    error::{AppError, AppResult},
    http::client::ClientMeta,
};

pub const KINDS: [&str; 3] = ["open", "won", "lost"];
const MAX_STAGES: usize = 20;
const MAX_PIPELINES: i64 = 20;

#[derive(Debug, Clone, Serialize, ToSchema, sqlx::FromRow)]
pub struct Stage {
    pub id: Uuid,
    pub pipeline_id: Uuid,
    pub name: String,
    /// `open`, `won` or `lost`.
    pub kind: String,
    pub probability: i16,
    pub sort_order: i32,
    /// Live opportunities currently in this stage.
    pub opportunity_count: i64,
    pub version: i32,
}

#[derive(Debug, Clone, Serialize, ToSchema, sqlx::FromRow)]
pub struct Pipeline {
    pub id: Uuid,
    pub name: String,
    pub is_default: bool,
    pub is_active: bool,
    pub sort_order: i32,
    pub version: i32,
    #[sqlx(skip)]
    pub stages: Vec<Stage>,
}

const STAGE_SELECT: &str = "SELECT s.id, s.pipeline_id, s.name, s.kind, s.probability, s.sort_order,
        (SELECT count(*) FROM opportunities o WHERE o.stage_id = s.id AND o.deleted_at IS NULL) AS opportunity_count,
        s.version
   FROM pipeline_stages s";

/// All pipelines with their stages in board order.
pub async fn load_all(ctx: &mut CompanyCtx) -> AppResult<Vec<Pipeline>> {
    let mut pipelines: Vec<Pipeline> = sqlx::query_as(
        "SELECT id, name, is_default, is_active, sort_order, version FROM pipelines
          ORDER BY is_default DESC, sort_order, lower(name)",
    )
    .fetch_all(ctx.tx.conn())
    .await?;
    let stages: Vec<Stage> =
        sqlx::query_as(&format!("{STAGE_SELECT} ORDER BY s.sort_order, s.name")).fetch_all(ctx.tx.conn()).await?;
    for p in &mut pipelines {
        p.stages = stages.iter().filter(|s| s.pipeline_id == p.id).cloned().collect();
    }
    Ok(pipelines)
}

pub async fn load_one(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<Pipeline> {
    load_all(ctx).await?.into_iter().find(|p| p.id == id).ok_or(AppError::NotFound)
}

/// The company's default pipeline id.
pub async fn default_id(ctx: &mut CompanyCtx) -> AppResult<Uuid> {
    sqlx::query_scalar("SELECT id FROM pipelines WHERE is_default")
        .fetch_optional(ctx.tx.conn())
        .await?
        .ok_or_else(|| AppError::Conflict("no default pipeline is set".into()))
}

fn require_reader(ctx: &CompanyCtx) -> AppResult<()> {
    if ctx.principal.decide(&SALES_OPPORTUNITIES_VIEW).is_allowed()
        || ctx.principal.decide(&SALES_PIPELINES_MANAGE).is_allowed()
    {
        Ok(())
    } else {
        Err(AppError::Forbidden("missing permission `sales.opportunities.view`".into()))
    }
}

#[utoipa::path(get, path = "/api/v1/pipelines", tag = "sales", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 200, body = Vec<Pipeline>), (status = 403)))]
pub async fn list(mut ctx: CompanyCtx) -> AppResult<Json<Vec<Pipeline>>> {
    require_reader(&ctx)?;
    let out = load_all(&mut ctx).await?;
    ctx.commit().await?;
    Ok(Json(out))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct StageInput {
    pub name: String,
    /// `open` (default), `won` or `lost`.
    #[serde(default)]
    pub kind: Option<String>,
    /// 0–100; fixed at 100 for won and 0 for lost stages.
    #[serde(default)]
    pub probability: Option<i16>,
}

struct CleanStage {
    name: String,
    kind: String,
    probability: i16,
}

fn clean_stage(s: &StageInput, field: &str) -> AppResult<CleanStage> {
    let name = clean_required(field, &s.name, 60)?;
    let kind = s.kind.clone().unwrap_or_else(|| "open".into());
    let probability = match kind.as_str() {
        "won" => 100,
        "lost" => 0,
        "open" => match s.probability {
            Some(p) if (0..=100).contains(&p) => p,
            Some(_) => return Err(invalid(field, "probability must be between 0 and 100")),
            None => 50,
        },
        _ => return Err(invalid(field, "kind must be open, won or lost")),
    };
    Ok(CleanStage { name, kind, probability })
}

fn check_kinds<'a>(kinds: impl Iterator<Item = &'a str>) -> AppResult<()> {
    let kinds: Vec<&str> = kinds.collect();
    for k in KINDS {
        if !kinds.contains(&k) {
            return Err(invalid("stages", "a pipeline needs at least one open, one won and one lost stage"));
        }
    }
    Ok(())
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreatePipeline {
    pub name: String,
    /// In board order. Needs at least one open, one won and one lost stage.
    pub stages: Vec<StageInput>,
    #[serde(default)]
    pub is_default: bool,
}

fn name_taken(e: sqlx::Error, field: &str) -> AppError {
    match &e {
        sqlx::Error::Database(d) if d.is_unique_violation() => invalid(field, "this name is already used"),
        _ => e.into(),
    }
}

#[utoipa::path(post, path = "/api/v1/pipelines", tag = "sales", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")), request_body = CreatePipeline,
    responses((status = 201, body = Pipeline), (status = 403), (status = 422)))]
pub async fn create(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Json(req): Json<CreatePipeline>,
) -> AppResult<(StatusCode, Json<Pipeline>)> {
    ctx.principal.require(&SALES_PIPELINES_MANAGE)?;
    let name = clean_required("name", &req.name, 80)?;
    if req.stages.len() > MAX_STAGES {
        return Err(invalid("stages", "a pipeline can have at most 20 stages"));
    }
    let stages: Vec<CleanStage> = req
        .stages
        .iter()
        .enumerate()
        .map(|(i, s)| clean_stage(s, &format!("stages[{i}]")))
        .collect::<AppResult<_>>()?;
    check_kinds(stages.iter().map(|s| s.kind.as_str()))?;
    let mut seen = std::collections::HashSet::new();
    if !stages.iter().all(|s| seen.insert(s.name.to_lowercase())) {
        return Err(invalid("stages", "stage names must be unique"));
    }
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM pipelines").fetch_one(ctx.tx.conn()).await?;
    if count >= MAX_PIPELINES {
        return Err(AppError::Conflict("a company can have at most 20 pipelines".into()));
    }
    if req.is_default {
        sqlx::query("UPDATE pipelines SET is_default = false WHERE is_default").execute(ctx.tx.conn()).await?;
    }
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO pipelines (company_id, name, is_default, sort_order)
         VALUES ($1, $2, $3, (SELECT coalesce(max(sort_order), 0) + 1 FROM pipelines)) RETURNING id",
    )
    .bind(ctx.company_id())
    .bind(&name)
    .bind(req.is_default || count == 0)
    .fetch_one(ctx.tx.conn())
    .await
    .map_err(|e| name_taken(e, "name"))?;
    for (i, s) in stages.iter().enumerate() {
        sqlx::query(
            "INSERT INTO pipeline_stages (company_id, pipeline_id, name, kind, probability, sort_order)
             VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(ctx.company_id())
        .bind(id)
        .bind(&s.name)
        .bind(&s.kind)
        .bind(s.probability)
        .bind(i as i32 + 1)
        .execute(ctx.tx.conn())
        .await?;
    }
    ctx.audit(&meta, "sales.pipeline.created", "pipeline", id, json!({ "name": name, "stages": stages.len() })).await?;
    let p = load_one(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(p)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdatePipeline {
    pub version: i32,
    #[serde(default)]
    pub name: Option<String>,
    /// Only `true` is meaningful: make this the default (the previous default stops being one).
    #[serde(default)]
    pub is_default: Option<bool>,
    #[serde(default)]
    pub is_active: Option<bool>,
}

#[utoipa::path(patch, path = "/api/v1/pipelines/{id}", tag = "sales", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)), request_body = UpdatePipeline,
    responses((status = 200, body = Pipeline), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn update(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<UpdatePipeline>,
) -> AppResult<Json<Pipeline>> {
    ctx.principal.require(&SALES_PIPELINES_MANAGE)?;
    let cur = load_one(&mut ctx, id).await?;
    if cur.version != req.version {
        return Err(stale());
    }
    let name = match &req.name {
        Some(n) => clean_required("name", n, 80)?,
        None => cur.name.clone(),
    };
    let is_default = cur.is_default || req.is_default == Some(true);
    if cur.is_default && req.is_default == Some(false) {
        return Err(invalid("is_default", "make another pipeline the default instead"));
    }
    let is_active = req.is_active.unwrap_or(cur.is_active);
    if is_default && !is_active {
        return Err(invalid("is_active", "the default pipeline cannot be deactivated"));
    }
    let mut changes = Map::new();
    diff(&mut changes, "name", json!(cur.name), json!(name));
    diff(&mut changes, "is_default", json!(cur.is_default), json!(is_default));
    diff(&mut changes, "is_active", json!(cur.is_active), json!(is_active));
    if changes.is_empty() {
        ctx.commit().await?;
        return Ok(Json(cur));
    }
    if is_default && !cur.is_default {
        sqlx::query("UPDATE pipelines SET is_default = false WHERE is_default").execute(ctx.tx.conn()).await?;
    }
    let n =
        sqlx::query("UPDATE pipelines SET name = $3, is_default = $4, is_active = $5 WHERE id = $1 AND version = $2")
            .bind(id)
            .bind(req.version)
            .bind(&name)
            .bind(is_default)
            .bind(is_active)
            .execute(ctx.tx.conn())
            .await
            .map_err(|e| name_taken(e, "name"))?
            .rows_affected();
    if n == 0 {
        return Err(stale());
    }
    ctx.audit(&meta, "sales.pipeline.updated", "pipeline", id, Value::Object(changes)).await?;
    let p = load_one(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(p))
}

#[utoipa::path(delete, path = "/api/v1/pipelines/{id}", tag = "sales", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    responses((status = 204), (status = 403), (status = 404), (status = 409)))]
pub async fn delete(mut ctx: CompanyCtx, meta: ClientMeta, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    ctx.principal.require(&SALES_PIPELINES_MANAGE)?;
    let cur = load_one(&mut ctx, id).await?;
    if cur.is_default {
        return Err(AppError::Conflict("the default pipeline cannot be deleted".into()));
    }
    let used: i64 = sqlx::query_scalar("SELECT count(*) FROM opportunities WHERE pipeline_id = $1")
        .bind(id)
        .fetch_one(ctx.tx.conn())
        .await?;
    if used > 0 {
        return Err(AppError::Conflict(
            "this pipeline has opportunities; deactivate it instead, or move them first".into(),
        ));
    }
    sqlx::query("DELETE FROM pipelines WHERE id = $1").bind(id).execute(ctx.tx.conn()).await?;
    ctx.audit(&meta, "sales.pipeline.deleted", "pipeline", id, json!({ "name": cur.name })).await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Add a stage. Open stages go after the last open stage; won and lost
/// stages go at the end.
#[utoipa::path(post, path = "/api/v1/pipelines/{id}/stages", tag = "sales", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)), request_body = StageInput,
    responses((status = 201, body = Pipeline), (status = 403), (status = 404), (status = 422)))]
pub async fn add_stage(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<StageInput>,
) -> AppResult<(StatusCode, Json<Pipeline>)> {
    ctx.principal.require(&SALES_PIPELINES_MANAGE)?;
    let p = load_one(&mut ctx, id).await?;
    if p.stages.len() >= MAX_STAGES {
        return Err(invalid("name", "a pipeline can have at most 20 stages"));
    }
    let s = clean_stage(&req, "name")?;
    let at = if s.kind == "open" {
        p.stages.iter().filter(|x| x.kind == "open").map(|x| x.sort_order).max().unwrap_or(0) + 1
    } else {
        p.stages.iter().map(|x| x.sort_order).max().unwrap_or(0) + 1
    };
    sqlx::query("UPDATE pipeline_stages SET sort_order = sort_order + 1 WHERE pipeline_id = $1 AND sort_order >= $2")
        .bind(id)
        .bind(at)
        .execute(ctx.tx.conn())
        .await?;
    let sid: Uuid = sqlx::query_scalar(
        "INSERT INTO pipeline_stages (company_id, pipeline_id, name, kind, probability, sort_order)
         VALUES ($1, $2, $3, $4, $5, $6) RETURNING id",
    )
    .bind(ctx.company_id())
    .bind(id)
    .bind(&s.name)
    .bind(&s.kind)
    .bind(s.probability)
    .bind(at)
    .fetch_one(ctx.tx.conn())
    .await
    .map_err(|e| name_taken(e, "name"))?;
    ctx.audit(&meta, "sales.stage.created", "pipeline", id, json!({ "stage_id": sid, "name": s.name, "kind": s.kind }))
        .await?;
    let p = load_one(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(p)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateStage {
    pub version: i32,
    #[serde(default)]
    pub name: Option<String>,
    /// Open stages only.
    #[serde(default)]
    pub probability: Option<i16>,
}

async fn stage(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<Stage> {
    sqlx::query_as(&format!("{STAGE_SELECT} WHERE s.id = $1"))
        .bind(id)
        .fetch_optional(ctx.tx.conn())
        .await?
        .ok_or(AppError::NotFound)
}

/// Rename a stage or change an open stage's probability. Open
/// opportunities in the stage take the new probability.
#[utoipa::path(patch, path = "/api/v1/pipeline-stages/{id}", tag = "sales", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)), request_body = UpdateStage,
    responses((status = 200, body = Pipeline), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn update_stage(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<UpdateStage>,
) -> AppResult<Json<Pipeline>> {
    ctx.principal.require(&SALES_PIPELINES_MANAGE)?;
    let cur = stage(&mut ctx, id).await?;
    if cur.version != req.version {
        return Err(stale());
    }
    let name = match &req.name {
        Some(n) => clean_required("name", n, 60)?,
        None => cur.name.clone(),
    };
    let probability = match req.probability {
        None => cur.probability,
        Some(p) if cur.kind != "open" && p != cur.probability => {
            return Err(invalid("probability", "won and lost stages have a fixed probability"));
        }
        Some(p) if !(0..=100).contains(&p) => return Err(invalid("probability", "must be between 0 and 100")),
        Some(p) => p,
    };
    let n = sqlx::query("UPDATE pipeline_stages SET name = $3, probability = $4 WHERE id = $1 AND version = $2")
        .bind(id)
        .bind(req.version)
        .bind(&name)
        .bind(probability)
        .execute(ctx.tx.conn())
        .await
        .map_err(|e| name_taken(e, "name"))?
        .rows_affected();
    if n == 0 {
        return Err(stale());
    }
    if probability != cur.probability {
        sqlx::query("UPDATE opportunities SET probability = $2 WHERE stage_id = $1 AND status = 'open'")
            .bind(id)
            .bind(probability)
            .execute(ctx.tx.conn())
            .await?;
    }
    ctx.audit(
        &meta,
        "sales.stage.updated",
        "pipeline",
        cur.pipeline_id,
        json!({ "stage_id": id, "name": name, "probability": probability }),
    )
    .await?;
    let p = load_one(&mut ctx, cur.pipeline_id).await?;
    ctx.commit().await?;
    Ok(Json(p))
}

/// Delete an empty stage. Deleted opportunities that still point at it are
/// moved to another stage of the same kind.
#[utoipa::path(delete, path = "/api/v1/pipeline-stages/{id}", tag = "sales", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    responses((status = 200, body = Pipeline), (status = 403), (status = 404), (status = 409)))]
pub async fn delete_stage(mut ctx: CompanyCtx, meta: ClientMeta, Path(id): Path<Uuid>) -> AppResult<Json<Pipeline>> {
    ctx.principal.require(&SALES_PIPELINES_MANAGE)?;
    let cur = stage(&mut ctx, id).await?;
    if cur.opportunity_count > 0 {
        return Err(AppError::Conflict("move the opportunities in this stage first".into()));
    }
    let p = load_one(&mut ctx, cur.pipeline_id).await?;
    check_kinds(p.stages.iter().filter(|s| s.id != id).map(|s| s.kind.as_str()))
        .map_err(|_| AppError::Conflict("a pipeline needs at least one open, one won and one lost stage".into()))?;
    let Some(heir) = p.stages.iter().find(|s| s.id != id && s.kind == cur.kind).map(|s| s.id) else {
        return Err(AppError::Conflict("a pipeline needs at least one open, one won and one lost stage".into()));
    };
    sqlx::query("UPDATE opportunities SET stage_id = $2 WHERE stage_id = $1 AND deleted_at IS NOT NULL")
        .bind(id)
        .bind(heir)
        .execute(ctx.tx.conn())
        .await?;
    sqlx::query("DELETE FROM pipeline_stages WHERE id = $1").bind(id).execute(ctx.tx.conn()).await?;
    ctx.audit(&meta, "sales.stage.deleted", "pipeline", cur.pipeline_id, json!({ "stage_id": id, "name": cur.name }))
        .await?;
    let p = load_one(&mut ctx, cur.pipeline_id).await?;
    ctx.commit().await?;
    Ok(Json(p))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct StageOrder {
    /// Every stage id of the pipeline, in the new order.
    pub stage_ids: Vec<Uuid>,
}

#[utoipa::path(put, path = "/api/v1/pipelines/{id}/stage-order", tag = "sales", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)), request_body = StageOrder,
    responses((status = 200, body = Pipeline), (status = 403), (status = 404), (status = 422)))]
pub async fn reorder(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<StageOrder>,
) -> AppResult<Json<Pipeline>> {
    ctx.principal.require(&SALES_PIPELINES_MANAGE)?;
    let p = load_one(&mut ctx, id).await?;
    let mut want: Vec<Uuid> = req.stage_ids.clone();
    let mut have: Vec<Uuid> = p.stages.iter().map(|s| s.id).collect();
    want.sort();
    have.sort();
    if want != have {
        return Err(invalid("stage_ids", "list every stage of this pipeline exactly once"));
    }
    for (i, sid) in req.stage_ids.iter().enumerate() {
        sqlx::query("UPDATE pipeline_stages SET sort_order = $2 WHERE id = $1 AND sort_order <> $2")
            .bind(sid)
            .bind(i as i32 + 1)
            .execute(ctx.tx.conn())
            .await?;
    }
    ctx.audit(&meta, "sales.stage.reordered", "pipeline", id, json!({ "stage_ids": req.stage_ids })).await?;
    let p = load_one(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(p))
}
