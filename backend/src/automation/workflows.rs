//! Building workflows: drafts, publishing versions, pausing, test runs and
//! run history. Published versions are immutable; runs pin the version they
//! started with. A workflow runs as the person who last changed it, with
//! that person's company membership (it fails if they leave).

use axum::{
    Json,
    extract::{Path, Query},
    http::StatusCode,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::{Definition, ENTITIES, STEP_TYPES, conditions_hold, events_of, settable, snapshot, validate};
use crate::{
    auth::invalid,
    authz::catalog::{AUTOMATION_WORKFLOWS_MANAGE, AUTOMATION_WORKFLOWS_VIEW},
    company::{CompanyCtx, clean_optional, clean_required, diff, nullable, stale},
    crm::paging,
    error::{AppError, AppResult},
    http::client::ClientMeta,
};

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct Workflow {
    pub id: Uuid,
    pub name: String,
    pub description: Option<String>,
    /// The draft being edited.
    #[schema(value_type = Definition)]
    pub definition: Value,
    pub published_version: Option<i32>,
    pub is_active: bool,
    /// The draft differs from the published version.
    pub has_draft_changes: bool,
    pub runs_total: i64,
    pub runs_failed: i64,
    pub last_run_at: Option<DateTime<Utc>>,
    /// Person whose access the workflow runs with.
    pub runs_as: Option<String>,
    pub updated_at: DateTime<Utc>,
    pub version: i32,
}

const SELECT: &str = "SELECT w.id, w.name, w.description, w.definition, w.published_version, w.is_active,
        (w.published_version IS NULL OR v.definition IS DISTINCT FROM w.definition) AS has_draft_changes,
        coalesce(s.total, 0) AS runs_total, coalesce(s.failed, 0) AS runs_failed, s.last_run_at,
        coalesce(u.display_name, u.full_name) AS runs_as, w.updated_at, w.version
   FROM workflows w
   LEFT JOIN workflow_versions v ON v.workflow_id = w.id AND v.number = w.published_version
   LEFT JOIN users u ON u.id = coalesce(w.updated_by, w.created_by)
   LEFT JOIN LATERAL (SELECT count(*) AS total, count(*) FILTER (WHERE r.status = 'failed') AS failed,
                             max(r.created_at) AS last_run_at
                        FROM workflow_runs r WHERE r.workflow_id = w.id) s ON true";

#[derive(Debug, Serialize, ToSchema)]
pub struct EntityCatalog {
    pub entity: String,
    pub events: Vec<String>,
    /// Built-in fields a `set_fields` step may change (custom fields: `custom.<key>`).
    pub settable: Vec<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Catalog {
    pub entities: Vec<EntityCatalog>,
    pub step_types: Vec<String>,
}

fn catalog() -> Catalog {
    Catalog {
        entities: ENTITIES
            .iter()
            .map(|e| EntityCatalog {
                entity: (*e).into(),
                events: events_of(e).iter().map(|s| (*s).into()).collect(),
                settable: settable(e).iter().map(|s| (*s).into()).collect(),
            })
            .collect(),
        step_types: STEP_TYPES.iter().map(|s| (*s).into()).collect(),
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct WorkflowList {
    pub data: Vec<Workflow>,
    pub can_manage: bool,
    pub catalog: Catalog,
}

#[utoipa::path(get, path = "/api/v1/workflows", tag = "automation", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 200, body = WorkflowList), (status = 403)))]
pub async fn list(mut ctx: CompanyCtx) -> AppResult<Json<WorkflowList>> {
    ctx.principal.require(&AUTOMATION_WORKFLOWS_VIEW)?;
    let data: Vec<Workflow> =
        sqlx::query_as(&format!("{SELECT} WHERE w.deleted_at IS NULL ORDER BY w.is_active DESC, lower(w.name)"))
            .fetch_all(ctx.tx.conn())
            .await?;
    let can_manage = ctx.principal.decide(&AUTOMATION_WORKFLOWS_MANAGE).is_allowed();
    ctx.commit().await?;
    Ok(Json(WorkflowList { data, can_manage, catalog: catalog() }))
}

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct VersionInfo {
    pub number: i32,
    pub published_by: Option<String>,
    pub published_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct WorkflowDetail {
    #[serde(flatten)]
    pub workflow: Workflow,
    /// The definition of the live version, if published.
    #[schema(value_type = Option<Definition>)]
    pub published: Option<Value>,
    pub versions: Vec<VersionInfo>,
    pub can_manage: bool,
    pub catalog: Catalog,
}

async fn load(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<Workflow> {
    sqlx::query_as(&format!("{SELECT} WHERE w.id = $1 AND w.deleted_at IS NULL"))
        .bind(id)
        .fetch_optional(ctx.tx.conn())
        .await?
        .ok_or(AppError::NotFound)
}

async fn detail(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<WorkflowDetail> {
    let workflow = load(ctx, id).await?;
    let published: Option<Value> = match workflow.published_version {
        Some(n) => {
            sqlx::query_scalar("SELECT definition FROM workflow_versions WHERE workflow_id = $1 AND number = $2")
                .bind(id)
                .bind(n)
                .fetch_optional(ctx.tx.conn())
                .await?
        }
        None => None,
    };
    let versions: Vec<VersionInfo> = sqlx::query_as(
        "SELECT v.number, coalesce(u.display_name, u.full_name) AS published_by, v.published_at
           FROM workflow_versions v LEFT JOIN users u ON u.id = v.published_by
          WHERE v.workflow_id = $1 ORDER BY v.number DESC LIMIT 50",
    )
    .bind(id)
    .fetch_all(ctx.tx.conn())
    .await?;
    let can_manage = ctx.principal.decide(&AUTOMATION_WORKFLOWS_MANAGE).is_allowed();
    Ok(WorkflowDetail { workflow, published, versions, can_manage, catalog: catalog() })
}

#[utoipa::path(get, path = "/api/v1/workflows/{id}", tag = "automation", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path, description = "Workflow id")),
    responses((status = 200, body = WorkflowDetail), (status = 403), (status = 404)))]
pub async fn get(mut ctx: CompanyCtx, Path(id): Path<Uuid>) -> AppResult<Json<WorkflowDetail>> {
    ctx.principal.require(&AUTOMATION_WORKFLOWS_VIEW)?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

/// Parse and check a draft definition, returning it normalised.
fn clean_definition(raw: &Value, publish: bool) -> AppResult<Value> {
    let def: Definition = serde_json::from_value(raw.clone())
        .map_err(|e| invalid("definition", &format!("is not a valid workflow: {e}")))?;
    validate(&def, publish)?;
    Ok(serde_json::to_value(def).unwrap_or_else(|_| json!({})))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateWorkflow {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[schema(value_type = Definition)]
    pub definition: Value,
}

#[utoipa::path(post, path = "/api/v1/workflows", tag = "automation", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    request_body = CreateWorkflow,
    responses((status = 201, body = WorkflowDetail), (status = 403), (status = 422)))]
pub async fn create(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Json(req): Json<CreateWorkflow>,
) -> AppResult<(StatusCode, Json<WorkflowDetail>)> {
    ctx.principal.require(&AUTOMATION_WORKFLOWS_MANAGE)?;
    let name = clean_required("name", &req.name, 120)?;
    let description = clean_optional("description", req.description.as_deref().unwrap_or(""), 500)?;
    let definition = clean_definition(&req.definition, false)?;
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM workflows WHERE deleted_at IS NULL").fetch_one(ctx.tx.conn()).await?;
    if count >= 200 {
        return Err(invalid("name", "a company can have at most 200 workflows"));
    }
    let me = ctx.user.user_id;
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO workflows (company_id, name, description, definition, created_by, updated_by)
         VALUES ($1, $2, $3, $4, $5, $5) RETURNING id",
    )
    .bind(ctx.company_id())
    .bind(&name)
    .bind(&description)
    .bind(&definition)
    .bind(me)
    .fetch_one(ctx.tx.conn())
    .await?;
    ctx.audit(&meta, "automation.workflow.created", "workflow", id, json!({ "name": name })).await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(d)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateWorkflow {
    pub version: i32,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<String>)]
    pub description: Option<Option<String>>,
    #[serde(default)]
    #[schema(value_type = Option<Definition>)]
    pub definition: Option<Value>,
}

/// Edit the draft. The live version keeps running until the next publish.
#[utoipa::path(patch, path = "/api/v1/workflows/{id}", tag = "automation", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path, description = "Workflow id")),
    request_body = UpdateWorkflow,
    responses((status = 200, body = WorkflowDetail), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn update(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<UpdateWorkflow>,
) -> AppResult<Json<WorkflowDetail>> {
    ctx.principal.require(&AUTOMATION_WORKFLOWS_MANAGE)?;
    let cur = load(&mut ctx, id).await?;
    if cur.version != req.version {
        return Err(stale());
    }
    let name = match &req.name {
        Some(n) => clean_required("name", n, 120)?,
        None => cur.name.clone(),
    };
    let description = match &req.description {
        Some(d) => clean_optional("description", d.as_deref().unwrap_or(""), 500)?,
        None => cur.description.clone(),
    };
    let definition = match &req.definition {
        Some(d) => clean_definition(d, false)?,
        None => cur.definition.clone(),
    };
    let mut changes = Map::new();
    diff(&mut changes, "name", json!(cur.name), json!(name));
    diff(&mut changes, "description", json!(cur.description), json!(description));
    if definition != cur.definition {
        changes.insert("definition".into(), json!("changed"));
    }
    let n = sqlx::query(
        "UPDATE workflows SET name = $3, description = $4, definition = $5, updated_by = $6
          WHERE id = $1 AND version = $2 AND deleted_at IS NULL",
    )
    .bind(id)
    .bind(req.version)
    .bind(&name)
    .bind(&description)
    .bind(&definition)
    .bind(ctx.user.user_id)
    .execute(ctx.tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(stale());
    }
    if !changes.is_empty() {
        ctx.audit(&meta, "automation.workflow.updated", "workflow", id, Value::Object(changes)).await?;
    }
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct VersionRef {
    pub version: i32,
}

/// Publish the draft as a new version and switch the workflow on.
#[utoipa::path(post, path = "/api/v1/workflows/{id}/publish", tag = "automation", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path, description = "Workflow id")),
    request_body = VersionRef,
    responses((status = 200, body = WorkflowDetail), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn publish(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<VersionRef>,
) -> AppResult<Json<WorkflowDetail>> {
    ctx.principal.require(&AUTOMATION_WORKFLOWS_MANAGE)?;
    let cur = load(&mut ctx, id).await?;
    if cur.version != req.version {
        return Err(stale());
    }
    let definition = clean_definition(&cur.definition, true).map_err(|e| match e {
        AppError::Validation(v) => AppError::Validation(json!({ "definition": v })),
        other => other,
    })?;
    let def: Definition = serde_json::from_value(definition.clone()).map_err(|e| AppError::Internal(e.into()))?;
    let number = cur.published_version.unwrap_or(0) + 1;
    let me = ctx.user.user_id;
    sqlx::query(
        "INSERT INTO workflow_versions (company_id, workflow_id, number, definition, published_by)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(ctx.company_id())
    .bind(id)
    .bind(number)
    .bind(&definition)
    .bind(me)
    .execute(ctx.tx.conn())
    .await?;
    let n = sqlx::query(
        "UPDATE workflows SET definition = $3, published_version = $4, trigger_entity = $5, trigger_event = $6,
                is_active = true, updated_by = $7
          WHERE id = $1 AND version = $2",
    )
    .bind(id)
    .bind(req.version)
    .bind(&definition)
    .bind(number)
    .bind(&def.trigger.entity)
    .bind(&def.trigger.event)
    .bind(me)
    .execute(ctx.tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(stale());
    }
    ctx.audit(
        &meta,
        "automation.workflow.published",
        "workflow",
        id,
        json!({ "name": cur.name, "version": number, "trigger": def.trigger, "steps": def.steps.len() }),
    )
    .await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetActive {
    pub version: i32,
    pub active: bool,
}

/// Pause or resume. Pausing cancels runs that have not finished.
#[utoipa::path(post, path = "/api/v1/workflows/{id}/activate", tag = "automation", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path, description = "Workflow id")),
    request_body = SetActive,
    responses((status = 200, body = WorkflowDetail), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn activate(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<SetActive>,
) -> AppResult<Json<WorkflowDetail>> {
    ctx.principal.require(&AUTOMATION_WORKFLOWS_MANAGE)?;
    let cur = load(&mut ctx, id).await?;
    if cur.version != req.version {
        return Err(stale());
    }
    if req.active && cur.published_version.is_none() {
        return Err(invalid("active", "publish the workflow first"));
    }
    let n = sqlx::query("UPDATE workflows SET is_active = $3, updated_by = $4 WHERE id = $1 AND version = $2")
        .bind(id)
        .bind(req.version)
        .bind(req.active)
        .bind(ctx.user.user_id)
        .execute(ctx.tx.conn())
        .await?
        .rows_affected();
    if n == 0 {
        return Err(stale());
    }
    let cancelled = if req.active { 0 } else { cancel_open(&mut ctx, id, "the workflow was paused").await? };
    ctx.audit(
        &meta,
        if req.active { "automation.workflow.resumed" } else { "automation.workflow.paused" },
        "workflow",
        id,
        json!({ "name": cur.name, "cancelled_runs": cancelled }),
    )
    .await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

async fn cancel_open(ctx: &mut CompanyCtx, id: Uuid, why: &str) -> AppResult<u64> {
    Ok(sqlx::query(
        "UPDATE workflow_runs SET status = 'cancelled', last_error = $2, finished_at = now(), locked_until = NULL
          WHERE workflow_id = $1 AND status IN ('queued', 'waiting', 'retrying', 'running')",
    )
    .bind(id)
    .bind(why)
    .execute(ctx.tx.conn())
    .await?
    .rows_affected())
}

#[utoipa::path(delete, path = "/api/v1/workflows/{id}", tag = "automation", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path, description = "Workflow id")),
    responses((status = 204), (status = 403), (status = 404)))]
pub async fn delete(mut ctx: CompanyCtx, meta: ClientMeta, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    ctx.principal.require(&AUTOMATION_WORKFLOWS_MANAGE)?;
    let cur = load(&mut ctx, id).await?;
    sqlx::query("UPDATE workflows SET deleted_at = now(), is_active = false, updated_by = $2 WHERE id = $1")
        .bind(id)
        .bind(ctx.user.user_id)
        .execute(ctx.tx.conn())
        .await?;
    let cancelled = cancel_open(&mut ctx, id, "the workflow was deleted").await?;
    ctx.audit(
        &meta,
        "automation.workflow.deleted",
        "workflow",
        id,
        json!({ "name": cur.name, "cancelled_runs": cancelled }),
    )
    .await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct TestRun {
    pub record_id: Uuid,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TestResult {
    pub run_id: Uuid,
    /// Whether the record meets the workflow's conditions (test runs start either way).
    pub conditions_met: bool,
}

/// Start a run of the live version for a chosen record, now, whatever the
/// trigger and conditions — to try a workflow on real data.
#[utoipa::path(post, path = "/api/v1/workflows/{id}/test", tag = "automation", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path, description = "Workflow id")),
    request_body = TestRun,
    responses((status = 201, body = TestResult), (status = 403), (status = 404), (status = 422)))]
pub async fn test(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<TestRun>,
) -> AppResult<(StatusCode, Json<TestResult>)> {
    ctx.principal.require(&AUTOMATION_WORKFLOWS_MANAGE)?;
    let cur = load(&mut ctx, id).await?;
    let Some(number) = cur.published_version else {
        return Err(invalid("record_id", "publish the workflow before testing it"));
    };
    if !cur.is_active {
        return Err(invalid("record_id", "resume the workflow before testing it"));
    }
    let (vid, def): (Uuid, Value) =
        sqlx::query_as("SELECT id, definition FROM workflow_versions WHERE workflow_id = $1 AND number = $2")
            .bind(id)
            .bind(number)
            .fetch_one(ctx.tx.conn())
            .await?;
    let def: Definition = serde_json::from_value(def).map_err(|e| AppError::Internal(e.into()))?;
    let Some(payload) = snapshot(&mut ctx, &def.trigger.entity, req.record_id).await? else {
        return Err(invalid("record_id", "no such record"));
    };
    let conditions_met = conditions_hold(&def.conditions, &payload);
    let run_id: Uuid = sqlx::query_scalar(
        "INSERT INTO workflow_runs (company_id, workflow_id, version_id, event, record_type, record_id, payload, started_by)
         VALUES ($1, $2, $3, 'test', $4, $5, $6, $7) RETURNING id",
    )
    .bind(ctx.company_id())
    .bind(id)
    .bind(vid)
    .bind(&def.trigger.entity)
    .bind(req.record_id)
    .bind(&payload)
    .bind(ctx.user.user_id)
    .fetch_one(ctx.tx.conn())
    .await?;
    ctx.audit(
        &meta,
        "automation.workflow.tested",
        "workflow",
        id,
        json!({ "run_id": run_id, "record_id": req.record_id }),
    )
    .await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(TestResult { run_id, conditions_met })))
}

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct Run {
    pub id: Uuid,
    pub workflow_id: Uuid,
    pub workflow_name: String,
    pub version: i32,
    pub event: String,
    pub record_type: String,
    pub record_id: Uuid,
    /// The record's name when the run started.
    pub record_label: Option<String>,
    pub status: String,
    pub next_step: i32,
    pub step_count: i32,
    pub attempts: i32,
    pub next_attempt_at: DateTime<Utc>,
    pub last_error: Option<String>,
    pub created_at: DateTime<Utc>,
    pub started_at: Option<DateTime<Utc>>,
    pub finished_at: Option<DateTime<Utc>>,
}

pub const RUN_SELECT: &str = "SELECT r.id, r.workflow_id, w.name AS workflow_name, v.number AS version, r.event,
        r.record_type, r.record_id,
        coalesce(r.payload->>'full_name', r.payload->>'display_name', r.payload->>'title') AS record_label,
        r.status, r.next_step, coalesce(jsonb_array_length(v.definition->'steps'), 0) AS step_count, r.attempts,
        r.next_attempt_at, r.last_error, r.created_at, r.started_at, r.finished_at
   FROM workflow_runs r JOIN workflows w ON w.id = r.workflow_id JOIN workflow_versions v ON v.id = r.version_id";

#[derive(Debug, Deserialize, IntoParams)]
pub struct RunQuery {
    /// Filter by status.
    pub status: Option<String>,
    pub page: Option<i64>,
    pub per_page: Option<i64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RunPage {
    pub data: Vec<Run>,
    pub total: i64,
    pub page: i64,
    pub per_page: i64,
}

#[utoipa::path(get, path = "/api/v1/workflows/{id}/runs", tag = "automation", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path, description = "Workflow id"), RunQuery),
    responses((status = 200, body = RunPage), (status = 403), (status = 404)))]
pub async fn runs(mut ctx: CompanyCtx, Path(id): Path<Uuid>, Query(q): Query<RunQuery>) -> AppResult<Json<RunPage>> {
    ctx.principal.require(&AUTOMATION_WORKFLOWS_VIEW)?;
    load(&mut ctx, id).await?;
    let (page, per_page, offset) = paging(q.page, q.per_page);
    let status = q.status.filter(|s| !s.is_empty());
    let total: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM workflow_runs r WHERE r.workflow_id = $1 AND ($2::text IS NULL OR r.status = $2)",
    )
    .bind(id)
    .bind(&status)
    .fetch_one(ctx.tx.conn())
    .await?;
    let data: Vec<Run> = sqlx::query_as(&format!(
        "{RUN_SELECT} WHERE r.workflow_id = $1 AND ($2::text IS NULL OR r.status = $2)
          ORDER BY r.created_at DESC, r.id LIMIT $3 OFFSET $4"
    ))
    .bind(id)
    .bind(&status)
    .bind(per_page)
    .bind(offset)
    .fetch_all(ctx.tx.conn())
    .await?;
    ctx.commit().await?;
    Ok(Json(RunPage { data, total, page, per_page }))
}
