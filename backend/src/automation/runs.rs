//! One run of a workflow: its step-by-step log, retry and cancel.

use axum::{Json, extract::Path};
use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::{Value, json};
use utoipa::ToSchema;
use uuid::Uuid;

use super::{
    Step,
    workflows::{RUN_SELECT, Run},
};
use crate::{
    auth::invalid,
    authz::catalog::{AUTOMATION_WORKFLOWS_MANAGE, AUTOMATION_WORKFLOWS_VIEW},
    company::CompanyCtx,
    error::{AppError, AppResult},
    http::client::ClientMeta,
};

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct StepLog {
    pub id: Uuid,
    pub step_index: i32,
    pub step_type: String,
    pub attempt: i32,
    /// `succeeded`, `failed`, `skipped` or `waiting`.
    pub status: String,
    pub message: String,
    #[schema(value_type = Object)]
    pub output: Value,
    pub duration_ms: i32,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RunDetail {
    #[serde(flatten)]
    pub run: Run,
    /// The steps of the version this run uses.
    pub steps: Vec<Step>,
    pub logs: Vec<StepLog>,
    /// The record as it was when the run started.
    #[schema(value_type = Object)]
    pub payload: Value,
    pub can_manage: bool,
}

async fn load(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<Run> {
    sqlx::query_as(&format!("{RUN_SELECT} WHERE r.id = $1"))
        .bind(id)
        .fetch_optional(ctx.tx.conn())
        .await?
        .ok_or(AppError::NotFound)
}

async fn detail(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<RunDetail> {
    let run = load(ctx, id).await?;
    let (def, payload): (Value, Value) = sqlx::query_as(
        "SELECT v.definition, r.payload FROM workflow_runs r JOIN workflow_versions v ON v.id = r.version_id WHERE r.id = $1",
    )
    .bind(id)
    .fetch_one(ctx.tx.conn())
    .await?;
    let steps: Vec<Step> = def.get("steps").cloned().and_then(|s| serde_json::from_value(s).ok()).unwrap_or_default();
    let logs: Vec<StepLog> = sqlx::query_as(
        "SELECT id, step_index, step_type, attempt, status, message, output, duration_ms, created_at
           FROM workflow_step_logs WHERE run_id = $1 ORDER BY created_at, step_index, attempt LIMIT 500",
    )
    .bind(id)
    .fetch_all(ctx.tx.conn())
    .await?;
    let can_manage = ctx.principal.decide(&AUTOMATION_WORKFLOWS_MANAGE).is_allowed();
    Ok(RunDetail { run, steps, logs, payload, can_manage })
}

#[utoipa::path(get, path = "/api/v1/workflow-runs/{id}", tag = "automation", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path, description = "Run id")),
    responses((status = 200, body = RunDetail), (status = 403), (status = 404)))]
pub async fn get(mut ctx: CompanyCtx, Path(id): Path<Uuid>) -> AppResult<Json<RunDetail>> {
    ctx.principal.require(&AUTOMATION_WORKFLOWS_VIEW)?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

/// Retry a failed run from the step that failed.
#[utoipa::path(post, path = "/api/v1/workflow-runs/{id}/retry", tag = "automation", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path, description = "Run id")),
    responses((status = 200, body = RunDetail), (status = 403), (status = 404), (status = 422)))]
pub async fn retry(mut ctx: CompanyCtx, meta: ClientMeta, Path(id): Path<Uuid>) -> AppResult<Json<RunDetail>> {
    ctx.principal.require(&AUTOMATION_WORKFLOWS_MANAGE)?;
    let run = load(&mut ctx, id).await?;
    let live: bool = sqlx::query_scalar("SELECT is_active AND deleted_at IS NULL FROM workflows WHERE id = $1")
        .bind(run.workflow_id)
        .fetch_one(ctx.tx.conn())
        .await?;
    if !live {
        return Err(invalid("status", "resume the workflow before retrying its runs"));
    }
    let n = sqlx::query(
        "UPDATE workflow_runs SET status = 'queued', attempts = 0, next_attempt_at = now(), finished_at = NULL,
                locked_until = NULL
          WHERE id = $1 AND status = 'failed'",
    )
    .bind(id)
    .execute(ctx.tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(invalid("status", "only failed runs can be retried"));
    }
    ctx.audit(
        &meta,
        "automation.run.retried",
        "workflow_run",
        id,
        json!({ "workflow": run.workflow_name, "step": run.next_step }),
    )
    .await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

/// Stop a run that has not finished; steps already done stay done.
#[utoipa::path(post, path = "/api/v1/workflow-runs/{id}/cancel", tag = "automation", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path, description = "Run id")),
    responses((status = 200, body = RunDetail), (status = 403), (status = 404), (status = 422)))]
pub async fn cancel(mut ctx: CompanyCtx, meta: ClientMeta, Path(id): Path<Uuid>) -> AppResult<Json<RunDetail>> {
    ctx.principal.require(&AUTOMATION_WORKFLOWS_MANAGE)?;
    let run = load(&mut ctx, id).await?;
    let n = sqlx::query(
        "UPDATE workflow_runs SET status = 'cancelled', last_error = 'cancelled by a person', finished_at = now(),
                locked_until = NULL
          WHERE id = $1 AND status IN ('queued', 'waiting', 'retrying', 'running')",
    )
    .bind(id)
    .execute(ctx.tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(invalid("status", "this run has already finished"));
    }
    ctx.audit(&meta, "automation.run.cancelled", "workflow_run", id, json!({ "workflow": run.workflow_name })).await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}
