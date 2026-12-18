//! Runs workflows. A worker claims due runs (`app_claim_workflow_runs`),
//! then executes one step per transaction: the step's effects, its log line
//! and the run's step pointer commit together, so a finished step is never
//! repeated and a crash resumes at the step that was in progress. A failed
//! step is retried twice with backoff (30 s, then 2 min) before the run
//! fails; a person can retry a failed run from where it stopped.

use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use serde_json::{Map, Value, json};
use uuid::Uuid;

use super::{Conditions, Definition, Step, conditions_hold, render, settable, snapshot};
use crate::{
    AppState,
    auth::AuthUser,
    authz::load_principal,
    company::CompanyCtx,
    crm::{Parent, log_event, owner_placement},
    custom::entity,
    db::{TenantContext, TenantTx},
    error::{AppError, AppResult},
    http::client::ClientMeta,
    mail::OutgoingMail,
};

pub const MAX_ATTEMPTS: i32 = 3;
const LEASE_SECS: i32 = 120;

/// Run due workflow steps until there are none, in the background.
pub fn spawn(state: AppState) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        tracing::info!("workflow worker started");
        loop {
            match run_due(&state, 10).await {
                Ok(n) if n > 0 => continue,
                Ok(_) => tokio::time::sleep(Duration::from_secs(1)).await,
                Err(e) => {
                    tracing::warn!(error = %e, "workflow worker");
                    tokio::time::sleep(Duration::from_secs(5)).await;
                }
            }
        }
    })
}

/// Claim and execute up to `limit` due runs; returns how many were claimed.
pub async fn run_due(state: &AppState, limit: i32) -> anyhow::Result<usize> {
    let claimed: Vec<(Uuid, Uuid, Option<Uuid>)> =
        sqlx::query_as("SELECT id, company_id, run_as FROM app_claim_workflow_runs($1, $2)")
            .bind(limit)
            .bind(LEASE_SECS)
            .fetch_all(&state.pool)
            .await?;
    let n = claimed.len();
    for (run, company, run_as) in claimed {
        if let Err(e) = execute(state, run, company, run_as).await {
            tracing::warn!(error = %e, %run, "workflow run");
        }
    }
    Ok(n)
}

async fn ctx_for(state: &AppState, company: Uuid, user: Uuid) -> AppResult<CompanyCtx> {
    let mut tx = TenantTx::begin(&state.pool, TenantContext::new(user, company)).await?;
    let principal = load_principal(tx.conn(), user, company).await?;
    Ok(CompanyCtx { user: AuthUser { user_id: user, session_id: Uuid::nil() }, principal, tx, api_key: None })
}

#[derive(sqlx::FromRow)]
struct RunRow {
    status: String,
    next_step: i32,
    attempts: i32,
    record_type: String,
    record_id: Uuid,
    payload: Value,
    definition: Value,
    workflow_id: Uuid,
    live: bool,
}

enum Outcome {
    Done(String, Value),
    Wait(DateTime<Utc>, String),
    /// Park until people decide (or `until`, when the request expires); mail goes out after commit.
    Park(DateTime<Utc>, String, Value, Vec<OutgoingMail>),
    /// End the run successfully without the remaining steps.
    Stop(String),
}

#[allow(clippy::too_many_arguments)]
async fn log(
    ctx: &mut CompanyCtx,
    run: Uuid,
    index: i32,
    kind: &str,
    attempt: i32,
    status: &str,
    message: &str,
    output: &Value,
    started: Instant,
) -> AppResult<()> {
    let msg: String = message.chars().take(1000).collect();
    sqlx::query(
        "INSERT INTO workflow_step_logs (company_id, run_id, step_index, step_type, attempt, status, message, output, duration_ms)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(ctx.company_id())
    .bind(run)
    .bind(index)
    .bind(kind)
    .bind(attempt.max(1))
    .bind(status)
    .bind(&msg)
    .bind(output)
    .bind(i32::try_from(started.elapsed().as_millis()).unwrap_or(i32::MAX))
    .execute(ctx.tx.conn())
    .await?;
    Ok(())
}

/// Mark a run failed when it cannot even start (its publisher left the company).
async fn fail_outright(state: &AppState, company: Uuid, user: Uuid, run: Uuid, why: &str) -> AppResult<()> {
    let mut tx = TenantTx::begin(&state.pool, TenantContext::new(user, company)).await?;
    sqlx::query(
        "UPDATE workflow_runs SET status = 'failed', last_error = $2, finished_at = now(), locked_until = NULL WHERE id = $1",
    )
    .bind(run)
    .bind(why)
    .execute(tx.conn())
    .await?;
    tx.commit().await?;
    Ok(())
}

pub async fn execute(state: &AppState, run: Uuid, company: Uuid, run_as: Option<Uuid>) -> AppResult<()> {
    let Some(user) = run_as else {
        return Ok(());
    };
    loop {
        let mut ctx = match ctx_for(state, company, user).await {
            Ok(c) => c,
            Err(AppError::Forbidden(_)) | Err(AppError::NotFound) => {
                return fail_outright(
                    state,
                    company,
                    user,
                    run,
                    "the person who published this workflow is no longer a member; publish it again",
                )
                .await;
            }
            Err(e) => return Err(e),
        };
        let r: Option<RunRow> = sqlx::query_as(
            "SELECT r.status, r.next_step, r.attempts, r.record_type, r.record_id, r.payload, v.definition, r.workflow_id,
                    (w.is_active AND w.deleted_at IS NULL) AS live
               FROM workflow_runs r JOIN workflow_versions v ON v.id = r.version_id JOIN workflows w ON w.id = r.workflow_id
              WHERE r.id = $1 FOR UPDATE OF r",
        )
        .bind(run)
        .fetch_optional(ctx.tx.conn())
        .await?;
        let Some(r) = r else { return Ok(()) };
        if r.status != "running" {
            return Ok(());
        }
        if !r.live {
            sqlx::query(
                "UPDATE workflow_runs SET status = 'cancelled', last_error = 'the workflow was paused or deleted',
                        finished_at = now(), locked_until = NULL WHERE id = $1",
            )
            .bind(run)
            .execute(ctx.tx.conn())
            .await?;
            return ctx.commit().await;
        }
        // A parked approval that came due without a decision has expired.
        if r.next_step > 0 {
            let pending: Option<(Uuid, Option<DateTime<Utc>>)> = sqlx::query_as(
                "SELECT id, expires_at FROM approval_requests WHERE run_id = $1 AND step_index = $2 AND status = 'pending'",
            )
            .bind(run)
            .bind(r.next_step - 1)
            .fetch_optional(ctx.tx.conn())
            .await?;
            if let Some((req, expires)) = pending {
                if expires.is_some_and(|e| e <= Utc::now()) {
                    sqlx::query("UPDATE approval_requests SET status = 'expired', decided_at = now() WHERE id = $1")
                        .bind(req)
                        .execute(ctx.tx.conn())
                        .await?;
                    log(
                        &mut ctx,
                        run,
                        r.next_step - 1,
                        "request_approval",
                        1,
                        "skipped",
                        "no decision before the approval expired; stopped here",
                        &json!({ "request_id": req }),
                        Instant::now(),
                    )
                    .await?;
                    sqlx::query(
                        "UPDATE workflow_runs SET status = 'succeeded', finished_at = now(), locked_until = NULL WHERE id = $1",
                    )
                    .bind(run)
                    .execute(ctx.tx.conn())
                    .await?;
                } else {
                    // Still waiting for people; park again.
                    sqlx::query(
                        "UPDATE workflow_runs SET status = 'waiting', locked_until = NULL,
                                next_attempt_at = coalesce($2, now() + interval '100 years') WHERE id = $1",
                    )
                    .bind(run)
                    .bind(expires)
                    .execute(ctx.tx.conn())
                    .await?;
                }
                return ctx.commit().await;
            }
        }
        let def: Definition = serde_json::from_value(r.definition.clone())
            .map_err(|e| AppError::Internal(anyhow::anyhow!("stored workflow definition is invalid: {e}")))?;
        let index = r.next_step;
        let Some(step) = usize::try_from(index).ok().and_then(|i| def.steps.get(i)).cloned() else {
            sqlx::query(
                "UPDATE workflow_runs SET status = 'succeeded', finished_at = now(), locked_until = NULL, last_error = NULL
                  WHERE id = $1",
            )
            .bind(run)
            .execute(ctx.tx.conn())
            .await?;
            return ctx.commit().await;
        };
        let attempt = r.attempts + 1;
        let started = Instant::now();
        let outcome = run_step(&mut ctx, state, run, &r, &step).await;
        match outcome {
            Ok(Outcome::Done(msg, out)) => {
                log(&mut ctx, run, index, &step.kind, attempt, "succeeded", &msg, &out, started).await?;
                sqlx::query(
                    "UPDATE workflow_runs SET next_step = next_step + 1, attempts = 0, last_error = NULL,
                            locked_until = now() + make_interval(secs => $2) WHERE id = $1",
                )
                .bind(run)
                .bind(LEASE_SECS)
                .execute(ctx.tx.conn())
                .await?;
                ctx.commit().await?;
            }
            Ok(Outcome::Wait(until, msg)) => {
                log(&mut ctx, run, index, &step.kind, attempt, "waiting", &msg, &json!({ "until": until }), started)
                    .await?;
                sqlx::query(
                    "UPDATE workflow_runs SET next_step = next_step + 1, attempts = 0, status = 'waiting',
                            next_attempt_at = $2, locked_until = NULL WHERE id = $1",
                )
                .bind(run)
                .bind(until)
                .execute(ctx.tx.conn())
                .await?;
                return ctx.commit().await;
            }
            Ok(Outcome::Park(until, msg, out, mails)) => {
                log(&mut ctx, run, index, &step.kind, attempt, "waiting", &msg, &out, started).await?;
                sqlx::query(
                    "UPDATE workflow_runs SET next_step = next_step + 1, attempts = 0, status = 'waiting',
                            next_attempt_at = $2, locked_until = NULL WHERE id = $1",
                )
                .bind(run)
                .bind(until)
                .execute(ctx.tx.conn())
                .await?;
                ctx.commit().await?;
                for m in mails {
                    if let Err(e) = state.mailer.send(m).await {
                        tracing::warn!(error = %e, "approval email");
                    }
                }
                return Ok(());
            }
            Ok(Outcome::Stop(msg)) => {
                log(&mut ctx, run, index, &step.kind, attempt, "skipped", &msg, &json!({}), started).await?;
                sqlx::query(
                    "UPDATE workflow_runs SET status = 'succeeded', finished_at = now(), locked_until = NULL, last_error = NULL
                      WHERE id = $1",
                )
                .bind(run)
                .execute(ctx.tx.conn())
                .await?;
                return ctx.commit().await;
            }
            Err(e) => {
                // Undo the step's partial effects, then record the failure.
                drop(ctx);
                let msg = failure_message(&e);
                let mut ctx = ctx_for(state, company, user).await?;
                log(&mut ctx, run, index, &step.kind, attempt, "failed", &msg, &json!({}), started).await?;
                if attempt >= MAX_ATTEMPTS {
                    sqlx::query(
                        "UPDATE workflow_runs SET status = 'failed', attempts = $2, last_error = $3, finished_at = now(),
                                locked_until = NULL WHERE id = $1",
                    )
                    .bind(run)
                    .bind(attempt)
                    .bind(&msg)
                    .execute(ctx.tx.conn())
                    .await?;
                } else {
                    let backoff = 30 * 4_i32.pow(u32::try_from(attempt - 1).unwrap_or(0));
                    sqlx::query(
                        "UPDATE workflow_runs SET status = 'retrying', attempts = $2, last_error = $3, locked_until = NULL,
                                next_attempt_at = now() + make_interval(secs => $4) WHERE id = $1",
                    )
                    .bind(run)
                    .bind(attempt)
                    .bind(&msg)
                    .bind(backoff)
                    .execute(ctx.tx.conn())
                    .await?;
                }
                return ctx.commit().await;
            }
        }
    }
}

fn failure_message(e: &AppError) -> String {
    match e {
        AppError::Validation(fields) => {
            let parts: Vec<String> = fields
                .as_object()
                .map(|m| m.iter().map(|(k, v)| format!("{k} {}", v.as_str().unwrap_or("is invalid"))).collect())
                .unwrap_or_default();
            format!("invalid value: {}", parts.join("; "))
        }
        AppError::Internal(_) => "an internal error occurred".into(),
        other => other.to_string(),
    }
}

fn meta(run: Uuid) -> ClientMeta {
    ClientMeta { ip: None, user_agent: Some("workflow".into()), request_id: Some(format!("workflow-run:{run}")) }
}

fn cfg_str<'a>(c: &'a Value, k: &str) -> Option<&'a str> {
    c.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

/// The owner (or assignee) a step addresses.
fn person(v: Option<&str>, payload: &Value) -> Option<Uuid> {
    match v {
        Some("owner") => payload.get("owner_user_id").and_then(Value::as_str).and_then(|s| Uuid::parse_str(s).ok()),
        Some(s) => Uuid::parse_str(s).ok(),
        None => None,
    }
}

async fn is_member(ctx: &mut CompanyCtx, user: Uuid) -> AppResult<bool> {
    Ok(sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM company_memberships WHERE user_id = $1 AND status = 'active' AND company_id = app_current_company())")
        .bind(user)
        .fetch_one(ctx.tx.conn())
        .await?)
}

fn table_of(entity: &str) -> &'static str {
    match entity {
        "lead" => "leads",
        "customer" => "customers",
        "opportunity" => "opportunities",
        _ => "tasks",
    }
}

async fn run_step(ctx: &mut CompanyCtx, state: &AppState, run: Uuid, r: &RunRow, step: &Step) -> AppResult<Outcome> {
    let c = &step.config;
    // Steps see the record as it is now (it may have changed during a wait).
    let Some(now) = snapshot(ctx, &r.record_type, r.record_id).await? else {
        return Ok(Outcome::Stop("the record no longer exists".into()));
    };
    let _ = &r.payload;
    match step.kind.as_str() {
        "check" => {
            let cond: Conditions =
                serde_json::from_value(c.get("conditions").cloned().unwrap_or(json!({}))).unwrap_or_default();
            if conditions_hold(&cond, &now) {
                Ok(Outcome::Done("conditions met".into(), json!({})))
            } else {
                Ok(Outcome::Stop("conditions not met; stopped here".into()))
            }
        }
        "wait" => {
            let amount = c.get("amount").and_then(Value::as_i64).unwrap_or(1);
            let unit = cfg_str(c, "unit").unwrap_or("minutes");
            let d = match unit {
                "days" => chrono::Duration::days(amount),
                "hours" => chrono::Duration::hours(amount),
                _ => chrono::Duration::minutes(amount),
            };
            Ok(Outcome::Wait(Utc::now() + d, format!("waiting {amount} {unit}")))
        }
        "create_task" => create_task(ctx, run, r, &now, c).await,
        "request_approval" => {
            let at = super::approvals::Opening {
                run,
                step_index: r.next_step,
                workflow_id: r.workflow_id,
                record_type: &r.record_type,
                record_id: r.record_id,
            };
            let (until, msg, out, mails) = super::approvals::open(ctx, state, &at, &now, c).await?;
            Ok(Outcome::Park(until, msg, out, mails))
        }
        "set_fields" => set_fields(ctx, run, r, &now, c).await,
        "assign_owner" => assign_owner(ctx, run, r, c).await,
        "add_note" => {
            let body = render(cfg_str(c, "body").unwrap_or(""), &now);
            let body: String = body.chars().take(4000).collect();
            match r.record_type.as_str() {
                "task" => {
                    sqlx::query(
                        "INSERT INTO task_comments (company_id, task_id, author_user_id, body) VALUES ($1, $2, $3, $4)",
                    )
                    .bind(ctx.company_id())
                    .bind(r.record_id)
                    .bind(ctx.user.user_id)
                    .bind(&body)
                    .execute(ctx.tx.conn())
                    .await?;
                }
                t => {
                    let parent = match t {
                        "lead" => Parent::Lead(r.record_id),
                        "customer" => Parent::Customer(r.record_id),
                        _ => Parent::Opportunity(r.record_id),
                    };
                    log_event(ctx, parent, "workflow_note", &body, json!({ "run_id": run })).await?;
                }
            }
            Ok(Outcome::Done("note added".into(), json!({})))
        }
        "send_email" => {
            let to = match cfg_str(c, "to").unwrap_or("") {
                "owner" => now.get("owner_email").and_then(Value::as_str).map(str::to_owned),
                "record" => {
                    now.get("email").or_else(|| now.get("customer_email")).and_then(Value::as_str).map(str::to_owned)
                }
                addr => Some(addr.to_owned()),
            };
            let Some(to) = to.filter(|t| t.contains('@')) else {
                return Ok(Outcome::Done("no email address to send to; skipped".into(), json!({ "sent": false })));
            };
            let subject: String = render(cfg_str(c, "subject").unwrap_or(""), &now)
                .replace(['\r', '\n'], " ")
                .chars()
                .take(200)
                .collect();
            let body = render(cfg_str(c, "body").unwrap_or(""), &now);
            state
                .mailer
                .send(OutgoingMail { to: to.clone(), subject, body })
                .await
                .map_err(|e| AppError::BadRequest(format!("the email could not be sent: {e}")))?;
            Ok(Outcome::Done(format!("email sent to {to}"), json!({ "sent": true, "to": to })))
        }
        other => Err(AppError::BadRequest(format!("unknown step type {other}"))),
    }
}

async fn create_task(ctx: &mut CompanyCtx, run: Uuid, r: &RunRow, now: &Value, c: &Value) -> AppResult<Outcome> {
    let title: String = render(cfg_str(c, "title").unwrap_or("Follow up"), now).chars().take(200).collect();
    let title = if title.trim().is_empty() { "Follow up".to_owned() } else { title.trim().to_owned() };
    let description = cfg_str(c, "description").map(|d| render(d, now).chars().take(4000).collect::<String>());
    let priority = cfg_str(c, "priority").unwrap_or("medium");
    let mut assignee = person(cfg_str(c, "assignee"), now);
    if let Some(u) = assignee
        && !is_member(ctx, u).await?
    {
        assignee = None;
    }
    let (branch, dept) = match assignee {
        Some(u) => owner_placement(ctx, "assignee", u).await?,
        None => (None, None),
    };
    let due = match c.get("due_in_days").and_then(Value::as_i64) {
        Some(d) => Some(crate::sales::today(ctx).await? + chrono::Duration::days(d)),
        None => None,
    };
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO tasks (company_id, title, description, status, priority, due_date, assignee_user_id, branch_id,
                            department_id, created_by, position)
         VALUES ($1, $2, $3, 'todo', $4, $5, $6, $7, $8, $9,
                 (SELECT coalesce(max(position), 0) + 1024 FROM tasks
                   WHERE status = 'todo' AND project_id IS NULL AND deleted_at IS NULL))
         RETURNING id",
    )
    .bind(ctx.company_id())
    .bind(&title)
    .bind(&description)
    .bind(priority)
    .bind(due)
    .bind(assignee)
    .bind(branch)
    .bind(dept)
    .bind(ctx.user.user_id)
    .fetch_one(ctx.tx.conn())
    .await?;
    ctx.audit(
        &meta(run),
        "work.task.created",
        "task",
        id,
        json!({ "title": title, "by": "workflow", "run_id": run, "for": r.record_id }),
    )
    .await?;
    Ok(Outcome::Done(format!("created task “{title}”"), json!({ "task_id": id })))
}

async fn set_fields(ctx: &mut CompanyCtx, run: Uuid, r: &RunRow, now: &Value, c: &Value) -> AppResult<Outcome> {
    // Text values may use {{placeholders}} from the record.
    let values: Map<String, Value> = c
        .get("values")
        .and_then(Value::as_object)
        .map(|m| {
            m.iter()
                .map(|(k, v)| match v {
                    Value::String(s) if s.contains("{{") => (k.clone(), Value::String(render(s, now))),
                    other => (k.clone(), other.clone()),
                })
                .collect()
        })
        .unwrap_or_default();
    let table = table_of(&r.record_type);
    let mut custom = Map::new();
    let mut changes = Map::new();
    for (k, v) in &values {
        if let Some(ck) = k.strip_prefix("custom.") {
            custom.insert(ck.to_owned(), v.clone());
            continue;
        }
        if !settable(&r.record_type).contains(&k.as_str()) {
            return Err(crate::auth::invalid(k, "cannot be set by a workflow"));
        }
        let (sql, ok) = match (r.record_type.as_str(), k.as_str()) {
            ("lead", "status") => (
                "UPDATE leads SET status = $2 WHERE id = $1 AND status <> 'converted'",
                v.as_str().is_some_and(|s| ["new", "contacted", "qualified", "unqualified", "lost"].contains(&s)),
            ),
            ("customer", "status") => {
                ("UPDATE customers SET status = $2 WHERE id = $1", v.as_str().is_some_and(|s| s == "active" || s == "inactive"))
            }
            ("opportunity", "probability") => (
                "UPDATE opportunities SET probability = ($2)::int WHERE id = $1 AND status = 'open'",
                v.as_i64().is_some_and(|p| (0..=100).contains(&p)),
            ),
            ("task", "priority") => (
                "UPDATE tasks SET priority = $2 WHERE id = $1",
                v.as_str().is_some_and(|s| crate::work::tasks::PRIORITIES.contains(&s)),
            ),
            ("task", "status") => (
                "UPDATE tasks SET status = $2, completed_at = CASE WHEN $2 = 'done' THEN coalesce(completed_at, now()) END
                  WHERE id = $1",
                v.as_str().is_some_and(|s| crate::work::tasks::STATUSES.contains(&s)),
            ),
            _ => ("", false),
        };
        if !ok {
            return Err(crate::auth::invalid(k, "has a value this field does not accept"));
        }
        let text = match v {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        sqlx::query(sql).bind(r.record_id).bind(&text).execute(ctx.tx.conn()).await?;
        changes.insert(k.clone(), v.clone());
    }
    if !custom.is_empty() {
        let current: Value = sqlx::query_scalar(&format!("SELECT custom_data FROM {table} WHERE id = $1"))
            .bind(r.record_id)
            .fetch_one(ctx.tx.conn())
            .await?;
        let next = entity::apply(ctx, &r.record_type, &current, Some(&custom), Some(r.record_id)).await?;
        sqlx::query(&format!("UPDATE {table} SET custom_data = $2 WHERE id = $1"))
            .bind(r.record_id)
            .bind(&next)
            .execute(ctx.tx.conn())
            .await?;
        changes.insert("custom".into(), Value::Object(custom));
    }
    if r.record_type == "lead" {
        crate::crm::rescore(ctx, r.record_id).await?;
    }
    ctx.audit(
        &meta(run),
        &format!("automation.{}.updated", r.record_type),
        &r.record_type,
        r.record_id,
        Value::Object(changes.clone()),
    )
    .await?;
    let n = changes.len();
    Ok(Outcome::Done(format!("updated {n} field{}", if n == 1 { "" } else { "s" }), json!({ "set": changes })))
}

async fn assign_owner(ctx: &mut CompanyCtx, run: Uuid, r: &RunRow, c: &Value) -> AppResult<Outcome> {
    let users: Vec<Uuid> = c
        .get("users")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).filter_map(|s| Uuid::parse_str(s).ok()).collect())
        .unwrap_or_default();
    let mut active = Vec::new();
    for u in users {
        if is_member(ctx, u).await? {
            active.push(u);
        }
    }
    if active.is_empty() {
        return Err(crate::auth::invalid("users", "none of the chosen people is an active member"));
    }
    let pick = if cfg_str(c, "mode") == Some("first") {
        active[0]
    } else {
        // Round robin over this workflow's earlier assignments.
        let done: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM workflow_step_logs l JOIN workflow_runs x ON x.id = l.run_id
              WHERE x.workflow_id = $1 AND l.step_type = 'assign_owner' AND l.status = 'succeeded'",
        )
        .bind(r.workflow_id)
        .fetch_one(ctx.tx.conn())
        .await?;
        active[usize::try_from(done).unwrap_or(0) % active.len()]
    };
    let (branch, dept) = owner_placement(ctx, "owner", pick).await?;
    let column = if r.record_type == "task" { "assignee_user_id" } else { "owner_user_id" };
    let table = table_of(&r.record_type);
    let lead_guard = if r.record_type == "lead" { " AND status <> 'converted'" } else { "" };
    sqlx::query(&format!(
        "UPDATE {table} SET {column} = $2, branch_id = $3, department_id = $4 WHERE id = $1{lead_guard}"
    ))
    .bind(r.record_id)
    .bind(pick)
    .bind(branch)
    .bind(dept)
    .execute(ctx.tx.conn())
    .await?;
    let name: Option<String> = sqlx::query_scalar("SELECT coalesce(display_name, full_name) FROM users WHERE id = $1")
        .bind(pick)
        .fetch_optional(ctx.tx.conn())
        .await?;
    ctx.audit(
        &meta(run),
        &format!("automation.{}.assigned", r.record_type),
        &r.record_type,
        r.record_id,
        json!({ "to": pick }),
    )
    .await?;
    Ok(Outcome::Done(format!("assigned to {}", name.unwrap_or_default()), json!({ "user_id": pick })))
}
