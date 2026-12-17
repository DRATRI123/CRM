//! Opportunities: deals moving through a pipeline. The board orders cards
//! by a fractional `position` so a move rewrites one row; every write
//! carries the version the client saw.

use std::collections::HashMap;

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

use crate::custom::{entity, records::RefLabel};

use super::pipelines;
use crate::{
    auth::invalid,
    authz::{
        RecordAttrs,
        catalog::{
            CRM_CUSTOMERS_VIEW, CRM_LEADS_VIEW, SALES_OPPORTUNITIES_ASSIGN, SALES_OPPORTUNITIES_CREATE,
            SALES_OPPORTUNITIES_DELETE, SALES_OPPORTUNITIES_EDIT, SALES_OPPORTUNITIES_VIEW,
        },
    },
    automation,
    company::{CompanyCtx, clean_optional, clean_required, diff, nullable, stale},
    crm::{
        Parent, clean_money, currency_or_default, customer_attrs, lead_attrs, like_pattern, log_event, owner_placement,
        paging,
    },
    error::{AppError, AppResult},
    http::client::ClientMeta,
};

/// Gap between neighbouring cards when positions are (re)assigned.
const STEP: f64 = 1024.0;
/// Most cards returned per board column.
const COLUMN_LIMIT: i64 = 200;
/// Closed columns show deals closed within this many days.
const CLOSED_WINDOW_DAYS: i32 = 30;

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct Opportunity {
    pub id: Uuid,
    pub title: String,
    pub customer_id: Option<Uuid>,
    pub customer_name: Option<String>,
    pub lead_id: Option<Uuid>,
    pub lead_name: Option<String>,
    pub pipeline_id: Uuid,
    pub pipeline_name: String,
    pub stage_id: Uuid,
    pub stage_name: String,
    /// `open`, `won` or `lost` (from the stage).
    pub status: String,
    /// Decimal string.
    pub amount: String,
    pub currency: String,
    pub probability: i16,
    /// amount × probability, as a decimal string.
    pub weighted_amount: String,
    pub expected_close_date: Option<NaiveDate>,
    pub closed_at: Option<DateTime<Utc>>,
    pub lost_reason: Option<String>,
    pub description: Option<String>,
    pub position: f64,
    pub owner_user_id: Option<Uuid>,
    pub owner_name: Option<String>,
    pub branch_id: Option<Uuid>,
    pub department_id: Option<Uuid>,
    pub last_activity_at: Option<DateTime<Utc>>,
    /// Values of the company's custom fields, by field key.
    #[schema(value_type = Object)]
    pub custom_data: Value,
    /// Labels of the users, customers and records custom values link to
    /// (single-record responses only).
    #[sqlx(skip)]
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    pub custom_refs: HashMap<Uuid, RefLabel>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub version: i32,
    #[sqlx(skip)]
    pub can_edit: bool,
    #[sqlx(skip)]
    pub can_assign: bool,
    #[sqlx(skip)]
    pub can_delete: bool,
}

const SELECT: &str = "SELECT o.id, o.title, o.customer_id, c.display_name AS customer_name, o.lead_id,
        l.full_name AS lead_name, o.pipeline_id, p.name AS pipeline_name, o.stage_id, s.name AS stage_name,
        o.status, o.amount::text AS amount, o.currency::text AS currency, o.probability,
        round(o.amount * o.probability / 100.0, 2)::numeric(16,2)::text AS weighted_amount,
        o.expected_close_date, o.closed_at, o.lost_reason, o.description, o.position, o.owner_user_id,
        coalesce(u.display_name, u.full_name) AS owner_name, o.branch_id, o.department_id, o.last_activity_at,
        o.custom_data, o.created_at, o.updated_at, o.version
   FROM opportunities o
   JOIN pipelines p ON p.id = o.pipeline_id
   JOIN pipeline_stages s ON s.id = o.stage_id
   LEFT JOIN customers c ON c.id = o.customer_id
   LEFT JOIN leads l ON l.id = o.lead_id
   LEFT JOIN users u ON u.id = o.owner_user_id";

fn attrs(o: &Opportunity) -> RecordAttrs {
    RecordAttrs { owner_user_id: o.owner_user_id, branch_id: o.branch_id, department_id: o.department_id }
}

fn annotate(ctx: &CompanyCtx, o: &mut Opportunity) {
    let a = attrs(o);
    o.can_edit = ctx.principal.decide(&SALES_OPPORTUNITIES_EDIT).permits(&ctx.principal, &a);
    o.can_assign = ctx.principal.decide(&SALES_OPPORTUNITIES_ASSIGN).permits(&ctx.principal, &a);
    o.can_delete = ctx.principal.decide(&SALES_OPPORTUNITIES_DELETE).permits(&ctx.principal, &a);
}

async fn load(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<Opportunity> {
    let mut o: Opportunity = sqlx::query_as(&format!("{SELECT} WHERE o.id = $1 AND o.deleted_at IS NULL"))
        .bind(id)
        .fetch_optional(ctx.tx.conn())
        .await?
        .ok_or(AppError::NotFound)?;
    annotate(ctx, &mut o);
    o.custom_refs = entity::refs(ctx, "opportunity", &o.custom_data).await?;
    Ok(o)
}

fn parse_owner(ctx: &CompanyCtx, raw: Option<&str>) -> AppResult<(Option<Uuid>, bool)> {
    Ok(match raw {
        None | Some("") => (None, false),
        Some("me") => (Some(ctx.user.user_id), false),
        Some("unassigned") => (None, true),
        Some(s) => {
            (Some(Uuid::parse_str(s).map_err(|_| invalid("owner", "must be a user id, me or unassigned"))?), false)
        }
    })
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct OpportunityQuery {
    /// Title or customer contains this text.
    pub q: Option<String>,
    pub pipeline_id: Option<Uuid>,
    /// `open` (default), `won`, `lost` or `all`.
    pub status: Option<String>,
    /// A user id, `me` or `unassigned`.
    pub owner: Option<String>,
    pub customer_id: Option<Uuid>,
    pub lead_id: Option<Uuid>,
    /// `recent` (default), `close` (expected close date), `amount` or `title`.
    pub sort: Option<String>,
    /// Conditions on custom fields as a JSON list, e.g.
    /// `[{"field":"region","op":"eq","value":"west"}]`.
    pub custom: Option<String>,
    pub page: Option<i64>,
    pub per_page: Option<i64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct OpportunityPage {
    pub data: Vec<Opportunity>,
    pub total: i64,
    pub page: i64,
    pub per_page: i64,
}

#[utoipa::path(get, path = "/api/v1/opportunities", tag = "sales", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), OpportunityQuery),
    responses((status = 200, body = OpportunityPage), (status = 403), (status = 422)))]
pub async fn list(mut ctx: CompanyCtx, Query(q): Query<OpportunityQuery>) -> AppResult<Json<OpportunityPage>> {
    ctx.principal.require(&SALES_OPPORTUNITIES_VIEW)?;
    let filter = ctx.principal.decide(&SALES_OPPORTUNITIES_VIEW).scope_filter(&ctx.principal);
    let status = q.status.as_deref().unwrap_or("open");
    if !["open", "won", "lost", "all"].contains(&status) {
        return Err(invalid("status", "must be open, won, lost or all"));
    }
    let (owner, unassigned) = parse_owner(&ctx, q.owner.as_deref())?;
    let order = match q.sort.as_deref().unwrap_or("recent") {
        "recent" => "o.created_at DESC",
        "close" => "o.expected_close_date NULLS LAST, o.created_at DESC",
        "amount" => "o.amount DESC, o.created_at DESC",
        "title" => "lower(o.title), o.created_at DESC",
        _ => return Err(invalid("sort", "must be recent, close, amount or title")),
    };
    let (page, per_page, offset) = paging(q.page, q.per_page);
    let pattern = like_pattern(q.q.as_deref());
    let wh = "o.deleted_at IS NULL
          AND app_scope_permits($1, o.owner_user_id, o.branch_id, o.department_id)
          AND ($2::text IS NULL OR o.title ILIKE $2 OR c.display_name ILIKE $2 OR l.full_name ILIKE $2)
          AND ($3 = 'all' OR o.status = $3)
          AND ($4::uuid IS NULL OR o.pipeline_id = $4)
          AND ($5::uuid IS NULL OR o.owner_user_id = $5)
          AND (NOT $6 OR o.owner_user_id IS NULL)
          AND ($7::uuid IS NULL OR o.customer_id = $7)
          AND ($8::uuid IS NULL OR o.lead_id = $8)
          AND ($9::uuid[] IS NULL OR o.id = ANY($9))";
    let custom_ids = entity::filter_ids(&mut ctx, "opportunity", q.custom.as_deref()).await?;
    let total: i64 = sqlx::query_scalar(&format!(
        "SELECT count(*) FROM opportunities o LEFT JOIN customers c ON c.id = o.customer_id
           LEFT JOIN leads l ON l.id = o.lead_id WHERE {wh}"
    ))
    .bind(&filter)
    .bind(&pattern)
    .bind(status)
    .bind(q.pipeline_id)
    .bind(owner)
    .bind(unassigned)
    .bind(q.customer_id)
    .bind(q.lead_id)
    .bind(&custom_ids)
    .fetch_one(ctx.tx.conn())
    .await?;
    let mut rows: Vec<Opportunity> =
        sqlx::query_as(&format!("{SELECT} WHERE {wh} ORDER BY {order} LIMIT $10 OFFSET $11"))
            .bind(&filter)
            .bind(&pattern)
            .bind(status)
            .bind(q.pipeline_id)
            .bind(owner)
            .bind(unassigned)
            .bind(q.customer_id)
            .bind(q.lead_id)
            .bind(&custom_ids)
            .bind(per_page)
            .bind(offset)
            .fetch_all(ctx.tx.conn())
            .await?;
    for o in &mut rows {
        annotate(&ctx, o);
    }
    ctx.commit().await?;
    Ok(Json(OpportunityPage { data: rows, total, page, per_page }))
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct BoardQuery {
    /// Defaults to the company's default pipeline.
    pub pipeline_id: Option<Uuid>,
    /// A user id, `me` or `unassigned`.
    pub owner: Option<String>,
    pub q: Option<String>,
    /// Conditions on custom fields as a JSON list (see the list endpoint).
    pub custom: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BoardColumn {
    pub stage_id: Uuid,
    /// Cards in the column (closed columns: closed in the last 30 days).
    pub count: i64,
    /// Sum of amounts in the company currency.
    pub total: String,
    pub weighted: String,
    pub items: Vec<Opportunity>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Board {
    pub pipeline: pipelines::Pipeline,
    pub currency: String,
    pub columns: Vec<BoardColumn>,
    pub can_create: bool,
}

/// The pipeline board: one column per stage, cards in board order.
#[utoipa::path(get, path = "/api/v1/opportunities/board", tag = "sales", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), BoardQuery),
    responses((status = 200, body = Board), (status = 403), (status = 404), (status = 422)))]
pub async fn board(mut ctx: CompanyCtx, Query(q): Query<BoardQuery>) -> AppResult<Json<Board>> {
    ctx.principal.require(&SALES_OPPORTUNITIES_VIEW)?;
    let filter = ctx.principal.decide(&SALES_OPPORTUNITIES_VIEW).scope_filter(&ctx.principal);
    let pipeline_id = match q.pipeline_id {
        Some(p) => p,
        None => pipelines::default_id(&mut ctx).await?,
    };
    let pipeline = pipelines::load_one(&mut ctx, pipeline_id).await?;
    let (owner, unassigned) = parse_owner(&ctx, q.owner.as_deref())?;
    let pattern = like_pattern(q.q.as_deref());
    let currency = super::company_currency(&mut ctx).await?;
    let custom_ids = entity::filter_ids(&mut ctx, "opportunity", q.custom.as_deref()).await?;
    let wh = "o.deleted_at IS NULL AND o.pipeline_id = $2
          AND app_scope_permits($1, o.owner_user_id, o.branch_id, o.department_id)
          AND ($3::uuid IS NULL OR o.owner_user_id = $3)
          AND (NOT $4 OR o.owner_user_id IS NULL)
          AND ($5::text IS NULL OR o.title ILIKE $5 OR c.display_name ILIKE $5 OR l.full_name ILIKE $5)
          AND (o.status = 'open' OR o.closed_at > now() - make_interval(days => $6))
          AND ($8::uuid[] IS NULL OR o.id = ANY($8))";
    let stats: Vec<(Uuid, i64, String, String)> = sqlx::query_as(&format!(
        "SELECT o.stage_id, count(*),
                coalesce(sum(o.amount) FILTER (WHERE o.currency = $7), 0)::numeric(16,2)::text,
                coalesce(sum(round(o.amount * o.probability / 100.0, 2)) FILTER (WHERE o.currency = $7), 0)::numeric(16,2)::text
           FROM opportunities o LEFT JOIN customers c ON c.id = o.customer_id LEFT JOIN leads l ON l.id = o.lead_id
          WHERE {wh} GROUP BY o.stage_id"
    ))
    .bind(&filter)
    .bind(pipeline_id)
    .bind(owner)
    .bind(unassigned)
    .bind(&pattern)
    .bind(CLOSED_WINDOW_DAYS)
    .bind(&currency)
    .bind(&custom_ids)
    .fetch_all(ctx.tx.conn())
    .await?;
    let mut items: Vec<Opportunity> = sqlx::query_as(&format!(
        "SELECT * FROM (
            SELECT x.*, row_number() OVER (PARTITION BY x.stage_id ORDER BY x.position, x.created_at) AS rn
              FROM ({SELECT} WHERE {wh}) x
         ) y WHERE rn <= $7 ORDER BY position, created_at"
    ))
    .bind(&filter)
    .bind(pipeline_id)
    .bind(owner)
    .bind(unassigned)
    .bind(&pattern)
    .bind(CLOSED_WINDOW_DAYS)
    .bind(COLUMN_LIMIT)
    .bind(&custom_ids)
    .fetch_all(ctx.tx.conn())
    .await?;
    for o in &mut items {
        annotate(&ctx, o);
    }
    let mut columns: Vec<BoardColumn> = pipeline
        .stages
        .iter()
        .map(|s| {
            let st = stats.iter().find(|r| r.0 == s.id);
            BoardColumn {
                stage_id: s.id,
                count: st.map_or(0, |r| r.1),
                total: st.map_or_else(|| "0.00".into(), |r| r.2.clone()),
                weighted: st.map_or_else(|| "0.00".into(), |r| r.3.clone()),
                items: vec![],
            }
        })
        .collect();
    for o in items {
        if let Some(col) = columns.iter_mut().find(|c| c.stage_id == o.stage_id) {
            col.items.push(o);
        }
    }
    let can_create = ctx.principal.decide(&SALES_OPPORTUNITIES_CREATE).is_allowed();
    ctx.commit().await?;
    Ok(Json(Board { pipeline, currency, columns, can_create }))
}

#[utoipa::path(get, path = "/api/v1/opportunities/{id}", tag = "sales", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    responses((status = 200, body = Opportunity), (status = 403), (status = 404)))]
pub async fn get(mut ctx: CompanyCtx, Path(id): Path<Uuid>) -> AppResult<Json<Opportunity>> {
    let o = load(&mut ctx, id).await?;
    ctx.principal.require_for(&SALES_OPPORTUNITIES_VIEW, &attrs(&o))?;
    ctx.commit().await?;
    Ok(Json(o))
}

/// The stage, which must be in an active pipeline: `(pipeline_id, kind, probability)`.
async fn stage_info(ctx: &mut CompanyCtx, stage_id: Uuid) -> AppResult<(Uuid, String, i16)> {
    sqlx::query_as(
        "SELECT s.pipeline_id, s.kind, s.probability FROM pipeline_stages s JOIN pipelines p ON p.id = s.pipeline_id
          WHERE s.id = $1 AND p.is_active",
    )
    .bind(stage_id)
    .fetch_optional(ctx.tx.conn())
    .await?
    .ok_or_else(|| invalid("stage_id", "must be a stage of an active pipeline"))
}

/// The customer must be live and visible to the caller.
async fn check_customer(ctx: &mut CompanyCtx, id: Option<Uuid>) -> AppResult<()> {
    if let Some(id) = id {
        let a = customer_attrs(ctx, id).await.map_err(|_| invalid("customer_id", "unknown customer"))?;
        ctx.principal.require_for(&CRM_CUSTOMERS_VIEW, &a)?;
    }
    Ok(())
}

async fn check_lead(ctx: &mut CompanyCtx, id: Option<Uuid>) -> AppResult<()> {
    if let Some(id) = id {
        let a = lead_attrs(ctx, id).await.map_err(|_| invalid("lead_id", "unknown lead"))?;
        ctx.principal.require_for(&CRM_LEADS_VIEW, &a)?;
    }
    Ok(())
}

fn clean_amount(raw: Option<&str>) -> AppResult<String> {
    Ok(clean_money("amount", raw.unwrap_or(""))?.unwrap_or_else(|| "0.00".into()))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateOpportunity {
    pub title: String,
    #[serde(default)]
    pub customer_id: Option<Uuid>,
    #[serde(default)]
    pub lead_id: Option<Uuid>,
    /// Defaults to the first open stage of the default pipeline.
    #[serde(default)]
    pub stage_id: Option<Uuid>,
    /// Decimal string.
    #[serde(default)]
    pub amount: Option<String>,
    #[serde(default)]
    pub currency: Option<String>,
    #[serde(default)]
    pub expected_close_date: Option<NaiveDate>,
    #[serde(default)]
    pub description: Option<String>,
    /// Defaults to the caller; anyone else needs `sales.opportunities.assign`.
    #[serde(default)]
    pub owner_user_id: Option<Uuid>,
    /// Custom field values by key (`null` clears one). On create, required
    /// custom fields must be given.
    #[serde(default)]
    #[schema(value_type = Option<Object>)]
    pub custom: Option<Map<String, Value>>,
}

#[utoipa::path(post, path = "/api/v1/opportunities", tag = "sales", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")), request_body = CreateOpportunity,
    responses((status = 201, body = Opportunity), (status = 403), (status = 422)))]
pub async fn create(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Json(req): Json<CreateOpportunity>,
) -> AppResult<(StatusCode, Json<Opportunity>)> {
    ctx.principal.require(&SALES_OPPORTUNITIES_CREATE)?;
    let title = clean_required("title", &req.title, 200)?;
    let amount = clean_amount(req.amount.as_deref())?;
    let currency = currency_or_default(&mut ctx, req.currency.as_deref()).await?;
    let description = clean_optional("description", req.description.as_deref().unwrap_or(""), 4000)?;
    check_customer(&mut ctx, req.customer_id).await?;
    check_lead(&mut ctx, req.lead_id).await?;
    let stage_id = match req.stage_id {
        Some(s) => s,
        None => {
            let p = pipelines::default_id(&mut ctx).await?;
            sqlx::query_scalar(
                "SELECT id FROM pipeline_stages WHERE pipeline_id = $1 AND kind = 'open' ORDER BY sort_order LIMIT 1",
            )
            .bind(p)
            .fetch_one(ctx.tx.conn())
            .await?
        }
    };
    let (pipeline_id, kind, probability) = stage_info(&mut ctx, stage_id).await?;
    if kind != "open" {
        return Err(invalid("stage_id", "new opportunities start in an open stage"));
    }
    let owner = req.owner_user_id.unwrap_or(ctx.user.user_id);
    let (branch_id, department_id) = owner_placement(&mut ctx, "owner_user_id", owner).await?;
    let placed = RecordAttrs { owner_user_id: Some(owner), branch_id, department_id };
    ctx.principal.require_for(&SALES_OPPORTUNITIES_CREATE, &placed)?;
    if owner != ctx.user.user_id {
        ctx.principal.require_for(&SALES_OPPORTUNITIES_ASSIGN, &placed)?;
    }
    let custom =
        entity::apply(&mut ctx, "opportunity", &json!({}), Some(&req.custom.clone().unwrap_or_default()), None).await?;
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO opportunities (company_id, title, customer_id, lead_id, pipeline_id, stage_id, amount, currency,
                                    probability, expected_close_date, description, position, owner_user_id,
                                    branch_id, department_id, created_by, custom_data)
         VALUES ($1, $2, $3, $4, $5, $6, $7::numeric, $8, $9, $10, $11,
                 (SELECT coalesce(min(position), $16) - $16 FROM opportunities WHERE stage_id = $6),
                 $12, $13, $14, $15, $17)
         RETURNING id",
    )
    .bind(ctx.company_id())
    .bind(&title)
    .bind(req.customer_id)
    .bind(req.lead_id)
    .bind(pipeline_id)
    .bind(stage_id)
    .bind(&amount)
    .bind(&currency)
    .bind(probability)
    .bind(req.expected_close_date)
    .bind(&description)
    .bind(owner)
    .bind(branch_id)
    .bind(department_id)
    .bind(ctx.user.user_id)
    .bind(STEP)
    .bind(&custom)
    .fetch_one(ctx.tx.conn())
    .await?;
    log_event(&mut ctx, Parent::Opportunity(id), "created", "Opportunity created", json!({})).await?;
    automation::emit(&mut ctx, "opportunity", "created", id, &[]).await?;
    ctx.audit(&meta, "sales.opportunity.created", "opportunity", id, json!({ "title": title, "amount": amount }))
        .await?;
    let o = load(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(o)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateOpportunity {
    pub version: i32,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<Uuid>)]
    pub customer_id: Option<Option<Uuid>>,
    #[serde(default)]
    pub amount: Option<String>,
    #[serde(default)]
    pub currency: Option<String>,
    /// Open opportunities only; resets to the stage's on the next move.
    #[serde(default)]
    pub probability: Option<i16>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<NaiveDate>)]
    pub expected_close_date: Option<Option<NaiveDate>>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<String>)]
    pub description: Option<Option<String>>,
    /// Lost opportunities only.
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<String>)]
    pub lost_reason: Option<Option<String>>,
    /// Custom field values to change, by key (`null` clears one); keys
    /// left out keep their values.
    #[serde(default)]
    #[schema(value_type = Option<Object>)]
    pub custom: Option<Map<String, Value>>,
}

#[utoipa::path(patch, path = "/api/v1/opportunities/{id}", tag = "sales", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)), request_body = UpdateOpportunity,
    responses((status = 200, body = Opportunity), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn update(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<UpdateOpportunity>,
) -> AppResult<Json<Opportunity>> {
    let cur = load(&mut ctx, id).await?;
    ctx.principal.require_for(&SALES_OPPORTUNITIES_EDIT, &attrs(&cur))?;
    if cur.version != req.version {
        return Err(stale());
    }
    let title = match &req.title {
        Some(t) => clean_required("title", t, 200)?,
        None => cur.title.clone(),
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
    let amount = match &req.amount {
        Some(a) => clean_amount(Some(a))?,
        None => cur.amount.clone(),
    };
    let currency = match &req.currency {
        Some(c) => currency_or_default(&mut ctx, Some(c)).await?,
        None => cur.currency.clone(),
    };
    let probability = match req.probability {
        None => cur.probability,
        Some(p) if cur.status != "open" && p != cur.probability => {
            return Err(invalid("probability", "a closed opportunity keeps its probability"));
        }
        Some(p) if !(0..=100).contains(&p) => return Err(invalid("probability", "must be between 0 and 100")),
        Some(p) => p,
    };
    let expected = req.expected_close_date.unwrap_or(cur.expected_close_date);
    let description = match &req.description {
        None => cur.description.clone(),
        Some(d) => clean_optional("description", d.as_deref().unwrap_or(""), 4000)?,
    };
    let lost_reason = match &req.lost_reason {
        None => cur.lost_reason.clone(),
        Some(_) if cur.status != "lost" => return Err(invalid("lost_reason", "only lost opportunities have a reason")),
        Some(r) => clean_optional("lost_reason", r.as_deref().unwrap_or(""), 500)?,
    };
    let custom = entity::apply(&mut ctx, "opportunity", &cur.custom_data, req.custom.as_ref(), Some(id)).await?;
    let mut changes = Map::new();
    diff(&mut changes, "custom", cur.custom_data.clone(), custom.clone());
    diff(&mut changes, "title", json!(cur.title), json!(title));
    diff(&mut changes, "customer_id", json!(cur.customer_id), json!(customer_id));
    diff(&mut changes, "amount", json!(cur.amount), json!(amount));
    diff(&mut changes, "currency", json!(cur.currency), json!(currency));
    diff(&mut changes, "probability", json!(cur.probability), json!(probability));
    diff(&mut changes, "expected_close_date", json!(cur.expected_close_date), json!(expected));
    diff(&mut changes, "description", json!(cur.description), json!(description));
    diff(&mut changes, "lost_reason", json!(cur.lost_reason), json!(lost_reason));
    if changes.is_empty() {
        ctx.commit().await?;
        return Ok(Json(cur));
    }
    let n = sqlx::query(
        "UPDATE opportunities SET title = $3, customer_id = $4, amount = $5::numeric, currency = $6, probability = $7,
                expected_close_date = $8, description = $9, lost_reason = $10, custom_data = $11
          WHERE id = $1 AND version = $2",
    )
    .bind(id)
    .bind(req.version)
    .bind(&title)
    .bind(customer_id)
    .bind(&amount)
    .bind(&currency)
    .bind(probability)
    .bind(expected)
    .bind(&description)
    .bind(&lost_reason)
    .bind(&custom)
    .execute(ctx.tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(stale());
    }
    if amount != cur.amount {
        log_event(
            &mut ctx,
            Parent::Opportunity(id),
            "amount_changed",
            &format!("Amount changed from {} to {}", cur.amount, amount),
            json!({ "from": cur.amount, "to": amount, "currency": currency }),
        )
        .await?;
    }
    automation::emit_update(&mut ctx, "opportunity", id, &changes, &[]).await?;
    ctx.audit(&meta, "sales.opportunity.updated", "opportunity", id, Value::Object(changes)).await?;
    let o = load(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(o))
}

/// Midpoint between neighbours, or `None` when they are too close to split.
pub fn between(before: Option<f64>, after: Option<f64>) -> Option<f64> {
    let p = match (before, after) {
        (None, None) => 0.0,
        (Some(b), None) => b + STEP,
        (None, Some(a)) => a - STEP,
        (Some(b), Some(a)) => {
            let mid = b + (a - b) / 2.0;
            if !(mid > b && mid < a) || (a - b) < 1e-6 {
                return None;
            }
            mid
        }
    };
    p.is_finite().then_some(p)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct MoveOpportunity {
    pub version: i32,
    /// The stage to move to; may be in another active pipeline.
    pub stage_id: Uuid,
    /// Place the card right after this one in the target stage; `null` puts it on top.
    #[serde(default)]
    pub after_id: Option<Uuid>,
    /// Recorded when moving to a lost stage.
    #[serde(default)]
    pub lost_reason: Option<String>,
}

/// Move a card on the board: change stage and/or order. Moving into a won
/// or lost stage closes the opportunity; moving back to an open stage
/// reopens it.
#[utoipa::path(post, path = "/api/v1/opportunities/{id}/move", tag = "sales", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)), request_body = MoveOpportunity,
    responses((status = 200, body = Opportunity), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn move_card(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<MoveOpportunity>,
) -> AppResult<Json<Opportunity>> {
    let cur = load(&mut ctx, id).await?;
    ctx.principal.require_for(&SALES_OPPORTUNITIES_EDIT, &attrs(&cur))?;
    if cur.version != req.version {
        return Err(stale());
    }
    if req.after_id == Some(id) {
        return Err(invalid("after_id", "a card cannot follow itself"));
    }
    let (pipeline_id, kind, stage_probability) = stage_info(&mut ctx, req.stage_id).await?;
    let lost_reason = if kind == "lost" {
        clean_optional("lost_reason", req.lost_reason.as_deref().unwrap_or(""), 500)?
    } else {
        None
    };

    let position = place(&mut ctx, id, req.stage_id, req.after_id).await?;
    let stage_changed = req.stage_id != cur.stage_id;
    let probability = if stage_changed { stage_probability } else { cur.probability };
    let n = sqlx::query(
        "UPDATE opportunities
            SET pipeline_id = $3, stage_id = $4, status = $5, probability = $6, position = $7,
                closed_at = CASE WHEN $5 = 'open' THEN NULL ELSE coalesce(CASE WHEN status = $5 THEN closed_at END, now()) END,
                lost_reason = CASE WHEN $5 = 'lost' THEN coalesce($8, lost_reason) END
          WHERE id = $1 AND version = $2",
    )
    .bind(id)
    .bind(req.version)
    .bind(pipeline_id)
    .bind(req.stage_id)
    .bind(&kind)
    .bind(probability)
    .bind(position)
    .bind(&lost_reason)
    .execute(ctx.tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(stale());
    }
    if stage_changed {
        let to_name: String = sqlx::query_scalar("SELECT name FROM pipeline_stages WHERE id = $1")
            .bind(req.stage_id)
            .fetch_one(ctx.tx.conn())
            .await?;
        let (event, body) = match (cur.status.as_str(), kind.as_str()) {
            (_, "won") => ("won", "Marked as won".to_owned()),
            (_, "lost") => ("lost", "Marked as lost".to_owned()),
            ("won" | "lost", "open") => ("reopened", format!("Reopened in {to_name}")),
            _ => ("stage_changed", format!("Moved from {} to {to_name}", cur.stage_name)),
        };
        log_event(
            &mut ctx,
            Parent::Opportunity(id),
            event,
            &body,
            json!({ "from": cur.stage_name, "to": to_name, "from_stage_id": cur.stage_id,
                    "to_stage_id": req.stage_id, "reason": lost_reason }),
        )
        .await?;
        let stage = ["stage".to_owned()];
        automation::emit(&mut ctx, "opportunity", "stage_changed", id, &stage).await?;
        if (kind == "won" || kind == "lost") && cur.status != kind {
            automation::emit(&mut ctx, "opportunity", &kind, id, &stage).await?;
        }
        ctx.audit(
            &meta,
            "sales.opportunity.moved",
            "opportunity",
            id,
            json!({ "from_stage_id": cur.stage_id, "to_stage_id": req.stage_id, "status": kind }),
        )
        .await?;
    }
    let o = load(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(o))
}

/// A position right after `after_id` (or at the top) in `stage_id`,
/// renumbering the stage when neighbouring positions are exhausted.
async fn place(ctx: &mut CompanyCtx, id: Uuid, stage_id: Uuid, after_id: Option<Uuid>) -> AppResult<f64> {
    for attempt in 0..2 {
        let before: Option<f64> = match after_id {
            None => None,
            Some(a) => Some(
                sqlx::query_scalar(
                    "SELECT position FROM opportunities WHERE id = $1 AND stage_id = $2 AND deleted_at IS NULL",
                )
                .bind(a)
                .bind(stage_id)
                .fetch_optional(ctx.tx.conn())
                .await?
                .ok_or_else(|| invalid("after_id", "must be a card in the target stage"))?,
            ),
        };
        let next: Option<f64> = sqlx::query_scalar(
            "SELECT min(position) FROM opportunities
              WHERE stage_id = $1 AND id <> $2 AND deleted_at IS NULL AND ($3::float8 IS NULL OR position > $3)",
        )
        .bind(stage_id)
        .bind(id)
        .bind(before)
        .fetch_one(ctx.tx.conn())
        .await?;
        if let Some(p) = between(before, next) {
            return Ok(p);
        }
        if attempt == 0 {
            sqlx::query(
                "UPDATE opportunities o SET position = r.rn * $2
                   FROM (SELECT id, row_number() OVER (ORDER BY position, created_at) AS rn
                           FROM opportunities WHERE stage_id = $1 AND id <> $3) r
                  WHERE o.id = r.id",
            )
            .bind(stage_id)
            .bind(STEP)
            .bind(id)
            .execute(ctx.tx.conn())
            .await?;
        }
    }
    Err(AppError::Conflict("could not place the card; reload the board".into()))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct AssignOpportunity {
    pub version: i32,
    /// `null` leaves the opportunity unassigned.
    pub owner_user_id: Option<Uuid>,
}

#[utoipa::path(post, path = "/api/v1/opportunities/{id}/assign", tag = "sales", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)), request_body = AssignOpportunity,
    responses((status = 200, body = Opportunity), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn assign(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<AssignOpportunity>,
) -> AppResult<Json<Opportunity>> {
    let cur = load(&mut ctx, id).await?;
    ctx.principal.require_for(&SALES_OPPORTUNITIES_ASSIGN, &attrs(&cur))?;
    if cur.version != req.version {
        return Err(stale());
    }
    if req.owner_user_id == cur.owner_user_id {
        ctx.commit().await?;
        return Ok(Json(cur));
    }
    let (branch_id, department_id) = match req.owner_user_id {
        Some(u) => owner_placement(&mut ctx, "owner_user_id", u).await?,
        None => (cur.branch_id, cur.department_id),
    };
    let target = RecordAttrs { owner_user_id: req.owner_user_id, branch_id, department_id };
    ctx.principal.require_for(&SALES_OPPORTUNITIES_ASSIGN, &target)?;
    let n = sqlx::query(
        "UPDATE opportunities SET owner_user_id = $3, branch_id = $4, department_id = $5 WHERE id = $1 AND version = $2",
    )
    .bind(id)
    .bind(req.version)
    .bind(req.owner_user_id)
    .bind(branch_id)
    .bind(department_id)
    .execute(ctx.tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(stale());
    }
    let (event, body) =
        if req.owner_user_id.is_some() { ("assigned", "Owner changed") } else { ("unassigned", "Owner removed") };
    log_event(
        &mut ctx,
        Parent::Opportunity(id),
        event,
        body,
        json!({ "from": cur.owner_user_id, "to": req.owner_user_id }),
    )
    .await?;
    if req.owner_user_id.is_some() {
        automation::emit(&mut ctx, "opportunity", "assigned", id, &["owner_user_id".into()]).await?;
    }
    ctx.audit(
        &meta,
        "sales.opportunity.assigned",
        "opportunity",
        id,
        json!({ "from": cur.owner_user_id, "to": req.owner_user_id }),
    )
    .await?;
    let mut o: Opportunity =
        sqlx::query_as(&format!("{SELECT} WHERE o.id = $1")).bind(id).fetch_one(ctx.tx.conn()).await?;
    annotate(&ctx, &mut o);
    ctx.commit().await?;
    Ok(Json(o))
}

#[utoipa::path(delete, path = "/api/v1/opportunities/{id}", tag = "sales", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    responses((status = 204), (status = 403), (status = 404), (status = 409)))]
pub async fn delete(mut ctx: CompanyCtx, meta: ClientMeta, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    let cur = load(&mut ctx, id).await?;
    ctx.principal.require_for(&SALES_OPPORTUNITIES_DELETE, &attrs(&cur))?;
    let ordered: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM sales_orders WHERE opportunity_id = $1)")
        .bind(id)
        .fetch_one(ctx.tx.conn())
        .await?;
    if ordered {
        return Err(AppError::Conflict("this opportunity has sales orders and is kept for the record".into()));
    }
    sqlx::query("UPDATE opportunities SET deleted_at = now() WHERE id = $1").bind(id).execute(ctx.tx.conn()).await?;
    ctx.audit(&meta, "sales.opportunity.deleted", "opportunity", id, json!({ "title": cur.title })).await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Close an open opportunity as won in the first won stage of its pipeline
/// (used when a quotation becomes an order).
pub async fn mark_won(ctx: &mut CompanyCtx, id: Uuid, why: &str) -> AppResult<bool> {
    let row: Option<(Uuid, String)> = sqlx::query_as(
        "SELECT s.id, cur.name FROM opportunities o
           JOIN pipeline_stages cur ON cur.id = o.stage_id
           JOIN LATERAL (SELECT id FROM pipeline_stages WHERE pipeline_id = o.pipeline_id AND kind = 'won'
                          ORDER BY sort_order LIMIT 1) s ON true
          WHERE o.id = $1 AND o.status = 'open' AND o.deleted_at IS NULL",
    )
    .bind(id)
    .fetch_optional(ctx.tx.conn())
    .await?;
    let Some((won, from)) = row else { return Ok(false) };
    sqlx::query(
        "UPDATE opportunities SET stage_id = $2, status = 'won', probability = 100, closed_at = now(),
                position = (SELECT coalesce(min(position), $3) - $3 FROM opportunities WHERE stage_id = $2)
          WHERE id = $1",
    )
    .bind(id)
    .bind(won)
    .bind(STEP)
    .execute(ctx.tx.conn())
    .await?;
    log_event(ctx, Parent::Opportunity(id), "won", why, json!({ "from": from })).await?;
    let stage = ["stage".to_owned(), "status".to_owned()];
    automation::emit(ctx, "opportunity", "stage_changed", id, &stage).await?;
    automation::emit(ctx, "opportunity", "won", id, &stage).await?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_split_neighbours_and_detect_exhaustion() {
        assert_eq!(between(None, None), Some(0.0));
        assert_eq!(between(Some(10.0), None), Some(10.0 + STEP));
        assert_eq!(between(None, Some(10.0)), Some(10.0 - STEP));
        assert_eq!(between(Some(0.0), Some(1024.0)), Some(512.0));
        assert_eq!(between(Some(1.0), Some(1.0 + 1e-9)), None);
        assert_eq!(between(Some(5.0), Some(5.0)), None);
    }
}
