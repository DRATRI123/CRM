//! The activity timeline of a lead or customer: notes, calls, meetings and
//! emails people log, plus system events (created, status changed,
//! assigned, converted …). Anyone who may view the record may add to its
//! timeline; only the author edits an entry, and the author or someone who
//! may delete the record removes it. System events are permanent.

use axum::{
    Json,
    extract::{Path, Query},
    http::StatusCode,
};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::{Parent, customer_attrs, lead_attrs, rescore};
use crate::{
    auth::invalid,
    authz::catalog::{
        CRM_CUSTOMERS_DELETE, CRM_CUSTOMERS_VIEW, CRM_LEADS_DELETE, CRM_LEADS_VIEW, SALES_OPPORTUNITIES_DELETE,
        SALES_OPPORTUNITIES_VIEW,
    },
    company::{CompanyCtx, clean_required, stale},
    error::{AppError, AppResult},
    http::client::ClientMeta,
};

pub const KINDS: [&str; 4] = ["note", "call", "meeting", "email"];

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct Activity {
    pub id: Uuid,
    /// `note`, `call`, `meeting`, `email` or `system`.
    pub kind: String,
    pub body: String,
    /// System events: `created`, `status_changed`, `assigned`, `unassigned`,
    /// `converted`, `created_from_lead`, `lead_merged`, `contact_added`, `contact_removed`.
    pub event: Option<String>,
    #[schema(value_type = Object)]
    pub data: Value,
    pub occurred_at: DateTime<Utc>,
    pub author_user_id: Option<Uuid>,
    pub author_name: Option<String>,
    pub lead_id: Option<Uuid>,
    pub customer_id: Option<Uuid>,
    pub opportunity_id: Option<Uuid>,
    pub edited: bool,
    pub version: i32,
    #[sqlx(skip)]
    pub can_edit: bool,
    #[sqlx(skip)]
    pub can_delete: bool,
}

const SELECT: &str = "SELECT a.id, a.kind, a.body, a.event, a.data, a.occurred_at, a.author_user_id,
        coalesce(u.display_name, u.full_name) AS author_name, a.lead_id, a.customer_id,
        a.opportunity_id, a.version > 1 AS edited, a.version
   FROM crm_activities a LEFT JOIN users u ON u.id = a.author_user_id";

#[derive(Debug, Deserialize, IntoParams)]
pub struct TimelineQuery {
    pub lead_id: Option<Uuid>,
    pub customer_id: Option<Uuid>,
    pub opportunity_id: Option<Uuid>,
    /// Only entries of this kind (`note`, `call`, `meeting`, `email`, `system`).
    pub kind: Option<String>,
    /// Entries before this time (for paging back); newest first, 50 at a time.
    pub before: Option<DateTime<Utc>>,
}

fn target(lead: Option<Uuid>, customer: Option<Uuid>, opportunity: Option<Uuid>) -> AppResult<Parent> {
    match (lead, customer, opportunity) {
        (Some(l), None, None) => Ok(Parent::Lead(l)),
        (None, Some(c), None) => Ok(Parent::Customer(c)),
        (None, None, Some(o)) => Ok(Parent::Opportunity(o)),
        _ => Err(invalid("lead_id", "name exactly one of lead_id, customer_id or opportunity_id")),
    }
}

fn record(t: Parent) -> (&'static str, Uuid) {
    match t {
        Parent::Lead(id) => ("lead", id),
        Parent::Customer(id) => ("customer", id),
        Parent::Opportunity(id) => ("opportunity", id),
    }
}

/// Check the caller may view the parent; return whether they may delete it.
async fn authorize(ctx: &mut CompanyCtx, t: &Parent) -> AppResult<bool> {
    match t {
        Parent::Opportunity(id) => {
            let a = crate::sales::opportunity_attrs(ctx, *id).await?;
            ctx.principal.require_for(&SALES_OPPORTUNITIES_VIEW, &a)?;
            Ok(ctx.principal.decide(&SALES_OPPORTUNITIES_DELETE).permits(&ctx.principal, &a))
        }
        Parent::Lead(id) => {
            let a = lead_attrs(ctx, *id).await?;
            ctx.principal.require_for(&CRM_LEADS_VIEW, &a)?;
            Ok(ctx.principal.decide(&CRM_LEADS_DELETE).permits(&ctx.principal, &a))
        }
        Parent::Customer(id) => {
            let a = customer_attrs(ctx, *id).await?;
            ctx.principal.require_for(&CRM_CUSTOMERS_VIEW, &a)?;
            Ok(ctx.principal.decide(&CRM_CUSTOMERS_DELETE).permits(&ctx.principal, &a))
        }
    }
}

fn annotate(ctx: &CompanyCtx, a: &mut Activity, may_delete_parent: bool) {
    let mine = a.author_user_id == Some(ctx.user.user_id);
    let manual = a.kind != "system";
    a.can_edit = manual && mine;
    a.can_delete = manual && (mine || may_delete_parent);
}

/// A record's timeline, newest first. A customer's timeline includes the
/// history of the leads converted into it.
#[utoipa::path(get, path = "/api/v1/crm/timeline", tag = "crm", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), TimelineQuery),
    responses((status = 200, body = Vec<Activity>), (status = 403), (status = 404), (status = 422)))]
pub async fn timeline(mut ctx: CompanyCtx, Query(q): Query<TimelineQuery>) -> AppResult<Json<Vec<Activity>>> {
    let t = target(q.lead_id, q.customer_id, q.opportunity_id)?;
    if let Some(k) = q.kind.as_deref()
        && !KINDS.contains(&k)
        && k != "system"
    {
        return Err(invalid("kind", "unknown kind"));
    }
    let may_delete = authorize(&mut ctx, &t).await?;
    let (lead, customer, opportunity) = t.ids();
    let mut rows: Vec<Activity> = sqlx::query_as(&format!(
        "{SELECT}
          WHERE (a.lead_id = $1
                 OR a.customer_id = $2
                 OR a.opportunity_id = $5
                 OR a.lead_id IN (SELECT id FROM leads WHERE converted_customer_id = $2))
            AND ($3::text IS NULL OR a.kind = $3)
            AND ($4::timestamptz IS NULL OR a.occurred_at < $4)
          ORDER BY a.occurred_at DESC, a.created_at DESC
          LIMIT 50"
    ))
    .bind(lead)
    .bind(customer)
    .bind(&q.kind)
    .bind(q.before)
    .bind(opportunity)
    .fetch_all(ctx.tx.conn())
    .await?;
    for a in &mut rows {
        // Entries inherited from a converted lead follow the lead's rules only
        // for their author; the customer's delete right covers the rest.
        annotate(&ctx, a, may_delete);
    }
    ctx.commit().await?;
    Ok(Json(rows))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct LogActivity {
    #[serde(default)]
    pub lead_id: Option<Uuid>,
    #[serde(default)]
    pub customer_id: Option<Uuid>,
    #[serde(default)]
    pub opportunity_id: Option<Uuid>,
    /// `note`, `call`, `meeting` or `email`.
    pub kind: String,
    pub body: String,
    /// When it happened; defaults to now. At most a day ahead, five years back.
    #[serde(default)]
    pub occurred_at: Option<DateTime<Utc>>,
}

fn check_time(t: Option<DateTime<Utc>>) -> AppResult<DateTime<Utc>> {
    let now = Utc::now();
    let t = t.unwrap_or(now);
    if t > now + Duration::days(1) || t < now - Duration::days(5 * 366) {
        return Err(invalid("occurred_at", "must be within the past five years and not more than a day ahead"));
    }
    Ok(t)
}

async fn after_change(ctx: &mut CompanyCtx, a: (Option<Uuid>, Option<Uuid>, Option<Uuid>)) -> AppResult<()> {
    let (lead, customer, opportunity) = a;
    if let Some(o) = opportunity {
        sqlx::query(
            "UPDATE opportunities SET last_activity_at =
                (SELECT max(occurred_at) FROM crm_activities WHERE opportunity_id = $1 AND kind <> 'system')
              WHERE id = $1",
        )
        .bind(o)
        .execute(ctx.tx.conn())
        .await?;
    }
    if let Some(l) = lead {
        rescore(ctx, l).await?;
    }
    if let Some(c) = customer {
        sqlx::query(
            "UPDATE customers SET last_activity_at =
                (SELECT max(occurred_at) FROM crm_activities WHERE customer_id = $1 AND kind <> 'system')
              WHERE id = $1",
        )
        .bind(c)
        .execute(ctx.tx.conn())
        .await?;
    }
    Ok(())
}

#[utoipa::path(post, path = "/api/v1/crm/activities", tag = "crm", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")), request_body = LogActivity,
    responses((status = 201, body = Activity), (status = 403), (status = 404), (status = 422)))]
pub async fn create(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Json(req): Json<LogActivity>,
) -> AppResult<(StatusCode, Json<Activity>)> {
    let t = target(req.lead_id, req.customer_id, req.opportunity_id)?;
    if !KINDS.contains(&req.kind.as_str()) {
        return Err(invalid("kind", "must be note, call, meeting or email"));
    }
    let body = clean_required("body", &req.body, 10_000)?;
    let at = check_time(req.occurred_at)?;
    let may_delete = authorize(&mut ctx, &t).await?;
    if let Parent::Lead(id) = t {
        let converted: bool = sqlx::query_scalar("SELECT status = 'converted' FROM leads WHERE id = $1")
            .bind(id)
            .fetch_one(ctx.tx.conn())
            .await?;
        if converted {
            return Err(AppError::Conflict("this lead was converted; log activity on the customer".into()));
        }
    }
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO crm_activities (company_id, lead_id, customer_id, opportunity_id, kind, body, occurred_at,
                                     author_user_id)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8) RETURNING id",
    )
    .bind(ctx.company_id())
    .bind(req.lead_id)
    .bind(req.customer_id)
    .bind(req.opportunity_id)
    .bind(&req.kind)
    .bind(&body)
    .bind(at)
    .bind(ctx.user.user_id)
    .fetch_one(ctx.tx.conn())
    .await?;
    after_change(&mut ctx, t.ids()).await?;
    let (rtype, rid) = record(t);
    ctx.audit(&meta, "crm.activity.logged", rtype, rid, json!({ "activity_id": id, "kind": req.kind })).await?;
    let mut a: Activity =
        sqlx::query_as(&format!("{SELECT} WHERE a.id = $1")).bind(id).fetch_one(ctx.tx.conn()).await?;
    annotate(&ctx, &mut a, may_delete);
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(a)))
}

async fn load(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<(Activity, bool)> {
    let a: Activity = sqlx::query_as(&format!("{SELECT} WHERE a.id = $1"))
        .bind(id)
        .fetch_optional(ctx.tx.conn())
        .await?
        .ok_or(AppError::NotFound)?;
    let t = target(a.lead_id, a.customer_id, a.opportunity_id)?;
    let may_delete = authorize(ctx, &t).await?;
    Ok((a, may_delete))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct EditActivity {
    pub version: i32,
    pub body: String,
    #[serde(default)]
    pub occurred_at: Option<DateTime<Utc>>,
}

#[utoipa::path(patch, path = "/api/v1/crm/activities/{id}", tag = "crm", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)), request_body = EditActivity,
    responses((status = 200, body = Activity), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn update(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<EditActivity>,
) -> AppResult<Json<Activity>> {
    let (mut a, may_delete) = load(&mut ctx, id).await?;
    annotate(&ctx, &mut a, may_delete);
    if !a.can_edit {
        return Err(AppError::Forbidden("only the author can edit this entry".into()));
    }
    let body = clean_required("body", &req.body, 10_000)?;
    let at = match req.occurred_at {
        Some(t) => check_time(Some(t))?,
        None => a.occurred_at,
    };
    let n = sqlx::query("UPDATE crm_activities SET body = $3, occurred_at = $4 WHERE id = $1 AND version = $2")
        .bind(id)
        .bind(req.version)
        .bind(&body)
        .bind(at)
        .execute(ctx.tx.conn())
        .await?
        .rows_affected();
    if n == 0 {
        return Err(stale());
    }
    let t = target(a.lead_id, a.customer_id, a.opportunity_id)?;
    after_change(&mut ctx, t.ids()).await?;
    let (rtype, rid) = record(t);
    ctx.audit(&meta, "crm.activity.edited", rtype, rid, json!({ "activity_id": id })).await?;
    let mut out: Activity =
        sqlx::query_as(&format!("{SELECT} WHERE a.id = $1")).bind(id).fetch_one(ctx.tx.conn()).await?;
    annotate(&ctx, &mut out, may_delete);
    ctx.commit().await?;
    Ok(Json(out))
}

#[utoipa::path(delete, path = "/api/v1/crm/activities/{id}", tag = "crm", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    responses((status = 204), (status = 403), (status = 404)))]
pub async fn delete(mut ctx: CompanyCtx, meta: ClientMeta, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    let (mut a, may_delete) = load(&mut ctx, id).await?;
    annotate(&ctx, &mut a, may_delete);
    if !a.can_delete {
        return Err(AppError::Forbidden("you cannot remove this entry".into()));
    }
    sqlx::query("DELETE FROM crm_activities WHERE id = $1").bind(id).execute(ctx.tx.conn()).await?;
    let t = target(a.lead_id, a.customer_id, a.opportunity_id)?;
    after_change(&mut ctx, t.ids()).await?;
    let (rtype, rid) = record(t);
    ctx.audit(&meta, "crm.activity.deleted", rtype, rid, json!({ "activity_id": id, "kind": a.kind })).await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
