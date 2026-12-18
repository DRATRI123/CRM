//! Leads: capture, search, assignment, status, scoring and conversion
//! into a customer.

use std::collections::HashMap;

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

use crate::custom::{entity, records::RefLabel};

use super::{
    Parent, check_source, clean_money, clean_phone, clean_tags, currency_or_default, find_duplicates, lead_attrs,
    like_pattern, log_event, owner_placement, paging, rescore,
};
use crate::{
    auth::invalid,
    authz::{
        RecordAttrs,
        catalog::{
            CRM_CUSTOMERS_CREATE, CRM_CUSTOMERS_EDIT, CRM_LEADS_ASSIGN, CRM_LEADS_CREATE, CRM_LEADS_DELETE,
            CRM_LEADS_EDIT, CRM_LEADS_VIEW,
        },
    },
    automation,
    company::{CompanyCtx, clean_address, clean_email, clean_optional, clean_required, diff, nullable, stale},
    error::{AppError, AppResult},
    http::client::ClientMeta,
};

pub const STATUSES: [&str; 6] = ["new", "contacted", "qualified", "unqualified", "lost", "converted"];
pub const OPEN: [&str; 3] = ["new", "contacted", "qualified"];

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct Lead {
    pub id: Uuid,
    pub full_name: String,
    pub company_name: Option<String>,
    pub title: Option<String>,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub source_id: Option<Uuid>,
    pub source_name: Option<String>,
    /// `new`, `contacted`, `qualified`, `unqualified`, `lost` or `converted`.
    pub status: String,
    /// 0–100; see the scoring rules in the CRM module.
    pub score: i16,
    /// Decimal string, e.g. `"125000.00"`.
    pub estimated_value: Option<String>,
    pub currency: Option<String>,
    pub tags: Vec<String>,
    #[schema(value_type = Object)]
    pub address: Value,
    pub description: Option<String>,
    pub lost_reason: Option<String>,
    pub owner_user_id: Option<Uuid>,
    pub owner_name: Option<String>,
    pub branch_id: Option<Uuid>,
    pub branch_name: Option<String>,
    pub department_id: Option<Uuid>,
    pub converted_customer_id: Option<Uuid>,
    pub converted_at: Option<DateTime<Utc>>,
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

const SELECT: &str = "SELECT l.id, l.full_name, l.company_name, l.title, l.email, l.phone, l.source_id,
        s.name AS source_name, l.status, l.score, l.estimated_value::text AS estimated_value,
        l.currency::text AS currency, l.tags, l.address, l.description, l.lost_reason, l.owner_user_id,
        coalesce(u.display_name, u.full_name) AS owner_name, l.branch_id, b.name AS branch_name, l.department_id,
        l.converted_customer_id, l.converted_at, l.last_activity_at, l.custom_data, l.created_at, l.updated_at, l.version
   FROM leads l
   LEFT JOIN lead_sources s ON s.id = l.source_id
   LEFT JOIN users u ON u.id = l.owner_user_id
   LEFT JOIN branches b ON b.id = l.branch_id";

fn attrs(l: &Lead) -> RecordAttrs {
    RecordAttrs { owner_user_id: l.owner_user_id, branch_id: l.branch_id, department_id: l.department_id }
}

fn annotate(ctx: &CompanyCtx, l: &mut Lead) {
    let a = attrs(l);
    let open = l.status != "converted";
    l.can_edit = open && ctx.principal.decide(&CRM_LEADS_EDIT).permits(&ctx.principal, &a);
    l.can_assign = open && ctx.principal.decide(&CRM_LEADS_ASSIGN).permits(&ctx.principal, &a);
    l.can_delete = ctx.principal.decide(&CRM_LEADS_DELETE).permits(&ctx.principal, &a);
}

async fn load(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<Lead> {
    let mut l: Lead = sqlx::query_as(&format!("{SELECT} WHERE l.id = $1 AND l.deleted_at IS NULL"))
        .bind(id)
        .fetch_optional(ctx.tx.conn())
        .await?
        .ok_or(AppError::NotFound)?;
    annotate(ctx, &mut l);
    l.custom_refs = entity::refs(ctx, "lead", &l.custom_data).await?;
    Ok(l)
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct LeadQuery {
    /// Name, company, email or phone contains this text.
    pub q: Option<String>,
    /// A status, `open` (new, contacted, qualified; default) or `all`.
    pub status: Option<String>,
    pub source_id: Option<Uuid>,
    /// A user id, `me` or `unassigned`.
    pub owner: Option<String>,
    pub tag: Option<String>,
    /// `recent` (default), `score`, `name`, `activity` or `value`.
    pub sort: Option<String>,
    /// Conditions on custom fields as a JSON list, e.g.
    /// `[{"field":"region","op":"eq","value":"west"}]`.
    pub custom: Option<String>,
    pub page: Option<i64>,
    pub per_page: Option<i64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct LeadPage {
    pub data: Vec<Lead>,
    pub total: i64,
    pub page: i64,
    pub per_page: i64,
}

/// Leads within the caller's `crm.leads.view` scope.
#[utoipa::path(get, path = "/api/v1/leads", tag = "crm", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), LeadQuery),
    responses((status = 200, body = LeadPage), (status = 403)))]
pub async fn list(mut ctx: CompanyCtx, Query(q): Query<LeadQuery>) -> AppResult<Json<LeadPage>> {
    ctx.principal.require(&CRM_LEADS_VIEW)?;
    let filter = ctx.principal.decide(&CRM_LEADS_VIEW);
    let status = q.status.as_deref().unwrap_or("open");
    if status != "open" && status != "all" && !STATUSES.contains(&status) {
        return Err(invalid("status", "unknown status"));
    }
    let (owner, unassigned) = match q.owner.as_deref() {
        None | Some("") => (None, false),
        Some("me") => (Some(ctx.user.user_id), false),
        Some("unassigned") => (None, true),
        Some(s) => {
            (Some(Uuid::parse_str(s).map_err(|_| invalid("owner", "must be a user id, me or unassigned"))?), false)
        }
    };
    let order = match q.sort.as_deref().unwrap_or("recent") {
        "recent" => "l.created_at DESC",
        "score" => "l.score DESC, l.created_at DESC",
        "name" => "lower(l.full_name), l.created_at DESC",
        "activity" => "l.last_activity_at DESC NULLS LAST, l.created_at DESC",
        "value" => "l.estimated_value DESC NULLS LAST, l.created_at DESC",
        _ => return Err(invalid("sort", "must be recent, score, name, activity or value")),
    };
    let (page, per_page, offset) = paging(q.page, q.per_page);
    let tag = q.tag.as_deref().map(str::trim).filter(|t| !t.is_empty());
    let pattern = like_pattern(q.q.as_deref());
    let filter_json = filter.scope_filter(&ctx.principal);
    let open: Vec<String> = OPEN.iter().map(|s| (*s).to_owned()).collect();
    let wh = "l.deleted_at IS NULL
          AND app_scope_permits($1, l.owner_user_id, l.branch_id, l.department_id)
          AND ($2::text IS NULL OR l.full_name ILIKE $2 OR l.company_name ILIKE $2 OR l.email ILIKE $2 OR l.phone ILIKE $2)
          AND CASE $3 WHEN 'open' THEN l.status = ANY($4) WHEN 'all' THEN true ELSE l.status = $3 END
          AND ($5::uuid IS NULL OR l.source_id = $5)
          AND ($6::uuid IS NULL OR l.owner_user_id = $6)
          AND (NOT $7 OR l.owner_user_id IS NULL)
          AND ($8::text IS NULL OR EXISTS (SELECT 1 FROM unnest(l.tags) t WHERE lower(t) = lower($8)))
          AND ($9::uuid[] IS NULL OR l.id = ANY($9))";
    let custom_ids = entity::filter_ids(&mut ctx, "lead", q.custom.as_deref()).await?;
    let total: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM leads l WHERE {wh}"))
        .bind(&filter_json)
        .bind(&pattern)
        .bind(status)
        .bind(&open)
        .bind(q.source_id)
        .bind(owner)
        .bind(unassigned)
        .bind(tag)
        .bind(&custom_ids)
        .fetch_one(ctx.tx.conn())
        .await?;
    let mut rows: Vec<Lead> = sqlx::query_as(&format!("{SELECT} WHERE {wh} ORDER BY {order} LIMIT $10 OFFSET $11"))
        .bind(&filter_json)
        .bind(&pattern)
        .bind(status)
        .bind(&open)
        .bind(q.source_id)
        .bind(owner)
        .bind(unassigned)
        .bind(tag)
        .bind(&custom_ids)
        .bind(per_page)
        .bind(offset)
        .fetch_all(ctx.tx.conn())
        .await?;
    for l in &mut rows {
        annotate(&ctx, l);
    }
    ctx.commit().await?;
    Ok(Json(LeadPage { data: rows, total, page, per_page }))
}

#[utoipa::path(get, path = "/api/v1/leads/{id}", tag = "crm", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    responses((status = 200, body = Lead), (status = 403), (status = 404)))]
pub async fn get(mut ctx: CompanyCtx, Path(id): Path<Uuid>) -> AppResult<Json<Lead>> {
    let l = load(&mut ctx, id).await?;
    ctx.principal.require_for(&CRM_LEADS_VIEW, &attrs(&l))?;
    ctx.commit().await?;
    Ok(Json(l))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateLead {
    pub full_name: String,
    #[serde(default)]
    pub company_name: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub phone: Option<String>,
    #[serde(default)]
    pub source_id: Option<Uuid>,
    /// Decimal string.
    #[serde(default)]
    pub estimated_value: Option<String>,
    #[serde(default)]
    pub currency: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    #[schema(value_type = Option<Object>)]
    pub address: Option<Value>,
    #[serde(default)]
    pub description: Option<String>,
    /// Defaults to the caller. Anyone else needs `crm.leads.assign`.
    #[serde(default)]
    pub owner_user_id: Option<Uuid>,
    /// Create even though a lead or customer has the same email or phone.
    #[serde(default)]
    pub allow_duplicate: bool,
    /// Custom field values by key (`null` clears one). On create, required
    /// custom fields must be given.
    #[serde(default)]
    #[schema(value_type = Option<Object>)]
    pub custom: Option<Map<String, Value>>,
}

fn opt(field: &str, v: &Option<String>, max: usize) -> AppResult<Option<String>> {
    clean_optional(field, v.as_deref().unwrap_or(""), max)
}

/// Create a lead. Fails with `409` if it looks like a duplicate unless
/// `allow_duplicate` is set (see `GET /crm/duplicates`).
#[utoipa::path(post, path = "/api/v1/leads", tag = "crm", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")), request_body = CreateLead,
    responses((status = 201, body = Lead), (status = 403), (status = 409), (status = 422)))]
pub async fn create(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Json(req): Json<CreateLead>,
) -> AppResult<(StatusCode, Json<Lead>)> {
    let id = insert(&mut ctx, &meta, &req).await?;
    let l = load(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(l)))
}

/// Validate and insert a lead (also used by imports); the caller commits.
pub async fn insert(ctx: &mut CompanyCtx, meta: &ClientMeta, req: &CreateLead) -> AppResult<Uuid> {
    ctx.principal.require(&CRM_LEADS_CREATE)?;
    let full_name = clean_required("full_name", &req.full_name, 200)?;
    let company_name = opt("company_name", &req.company_name, 200)?;
    let title = opt("title", &req.title, 120)?;
    let email = clean_email("email", req.email.as_deref().unwrap_or(""))?;
    let phone = clean_phone("phone", req.phone.as_deref().unwrap_or(""))?;
    let value = clean_money("estimated_value", req.estimated_value.as_deref().unwrap_or(""))?;
    let currency = match value {
        Some(_) => Some(currency_or_default(ctx, req.currency.as_deref()).await?),
        None => None,
    };
    let tags = clean_tags(&req.tags)?;
    let address = clean_address(req.address.as_ref().unwrap_or(&json!({})))?;
    let description = opt("description", &req.description, 4000)?;
    check_source(ctx, req.source_id).await?;

    let owner = req.owner_user_id.unwrap_or(ctx.user.user_id);
    let (branch_id, department_id) = owner_placement(ctx, "owner_user_id", owner).await?;
    let placed = RecordAttrs { owner_user_id: Some(owner), branch_id, department_id };
    ctx.principal.require_for(&CRM_LEADS_CREATE, &placed)?;
    if owner != ctx.user.user_id {
        ctx.principal.require_for(&CRM_LEADS_ASSIGN, &placed)?;
    }
    if !req.allow_duplicate && !find_duplicates(ctx, email.as_deref(), phone.as_deref(), None).await?.is_empty() {
        return Err(AppError::Conflict(
            "a lead or customer with this email or phone already exists; review it or create anyway".into(),
        ));
    }

    let custom = entity::apply(ctx, "lead", &json!({}), Some(&req.custom.clone().unwrap_or_default()), None).await?;
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO leads (company_id, full_name, company_name, title, email, phone, source_id, estimated_value,
                            currency, tags, address, description, owner_user_id, branch_id, department_id, created_by, custom_data)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8::numeric, $9, $10, $11, $12, $13, $14, $15, $16, $17) RETURNING id",
    )
    .bind(ctx.company_id())
    .bind(&full_name)
    .bind(&company_name)
    .bind(&title)
    .bind(&email)
    .bind(&phone)
    .bind(req.source_id)
    .bind(&value)
    .bind(&currency)
    .bind(&tags)
    .bind(&address)
    .bind(&description)
    .bind(owner)
    .bind(branch_id)
    .bind(department_id)
    .bind(ctx.user.user_id)
    .bind(&custom)
    .fetch_one(ctx.tx.conn())
    .await?;
    log_event(ctx, Parent::Lead(id), "created", "Lead created", json!({})).await?;
    if owner != ctx.user.user_id {
        log_event(ctx, Parent::Lead(id), "assigned", "Lead assigned", json!({ "to": owner })).await?;
    }
    rescore(ctx, id).await?;
    automation::emit(ctx, "lead", "created", id, &[]).await?;
    ctx.audit(meta, "crm.lead.created", "lead", id, json!({ "full_name": full_name, "owner_user_id": owner })).await?;
    Ok(id)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateLead {
    pub version: i32,
    #[serde(default)]
    pub full_name: Option<String>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<String>)]
    pub company_name: Option<Option<String>>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<String>)]
    pub title: Option<Option<String>>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<String>)]
    pub email: Option<Option<String>>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<String>)]
    pub phone: Option<Option<String>>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<Uuid>)]
    pub source_id: Option<Option<Uuid>>,
    /// `new`, `contacted`, `qualified`, `unqualified` or `lost` (convert with `/convert`).
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<String>)]
    pub estimated_value: Option<Option<String>>,
    #[serde(default)]
    pub currency: Option<String>,
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    #[serde(default)]
    #[schema(value_type = Option<Object>)]
    pub address: Option<Value>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<String>)]
    pub description: Option<Option<String>>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<String>)]
    pub lost_reason: Option<Option<String>>,
    /// Custom field values to change, by key (`null` clears one); keys
    /// left out keep their values.
    #[serde(default)]
    #[schema(value_type = Option<Object>)]
    pub custom: Option<Map<String, Value>>,
}

fn opt2(field: &str, v: &Option<Option<String>>, current: &Option<String>, max: usize) -> AppResult<Option<String>> {
    match v {
        None => Ok(current.clone()),
        Some(v) => clean_optional(field, v.as_deref().unwrap_or(""), max),
    }
}

#[utoipa::path(patch, path = "/api/v1/leads/{id}", tag = "crm", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)), request_body = UpdateLead,
    responses((status = 200, body = Lead), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn update(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<UpdateLead>,
) -> AppResult<Json<Lead>> {
    let cur = load(&mut ctx, id).await?;
    ctx.principal.require_for(&CRM_LEADS_EDIT, &attrs(&cur))?;
    if cur.status == "converted" {
        return Err(AppError::Conflict("a converted lead can no longer be changed".into()));
    }
    if cur.version != req.version {
        return Err(stale());
    }
    let full_name = match &req.full_name {
        Some(n) => clean_required("full_name", n, 200)?,
        None => cur.full_name.clone(),
    };
    let company_name = opt2("company_name", &req.company_name, &cur.company_name, 200)?;
    let title = opt2("title", &req.title, &cur.title, 120)?;
    let email = match &req.email {
        None => cur.email.clone(),
        Some(v) => clean_email("email", v.as_deref().unwrap_or(""))?,
    };
    let phone = match &req.phone {
        None => cur.phone.clone(),
        Some(v) => clean_phone("phone", v.as_deref().unwrap_or(""))?,
    };
    let source_id = match req.source_id {
        None => cur.source_id,
        Some(s) => {
            if s != cur.source_id {
                check_source(&mut ctx, s).await?;
            }
            s
        }
    };
    let status = match req.status.as_deref() {
        None => cur.status.clone(),
        Some("converted") => return Err(invalid("status", "use convert to turn a lead into a customer")),
        Some(s) if STATUSES.contains(&s) => s.to_owned(),
        Some(_) => return Err(invalid("status", "unknown status")),
    };
    let value = match &req.estimated_value {
        None => cur.estimated_value.clone(),
        Some(v) => clean_money("estimated_value", v.as_deref().unwrap_or(""))?,
    };
    let currency = match (&value, &req.currency) {
        (None, _) => None,
        (Some(_), Some(c)) => Some(currency_or_default(&mut ctx, Some(c)).await?),
        (Some(_), None) => match &cur.currency {
            Some(c) => Some(c.clone()),
            None => Some(currency_or_default(&mut ctx, None).await?),
        },
    };
    let tags = match &req.tags {
        Some(t) => clean_tags(t)?,
        None => cur.tags.clone(),
    };
    let address = match &req.address {
        Some(a) => clean_address(a)?,
        None => cur.address.clone(),
    };
    let description = opt2("description", &req.description, &cur.description, 4000)?;
    let lost_reason =
        if status == "lost" { opt2("lost_reason", &req.lost_reason, &cur.lost_reason, 500)? } else { None };

    let custom = entity::apply(&mut ctx, "lead", &cur.custom_data, req.custom.as_ref(), Some(id)).await?;
    let mut changes = Map::new();
    diff(&mut changes, "custom", cur.custom_data.clone(), custom.clone());
    diff(&mut changes, "full_name", json!(cur.full_name), json!(full_name));
    diff(&mut changes, "company_name", json!(cur.company_name), json!(company_name));
    diff(&mut changes, "title", json!(cur.title), json!(title));
    diff(&mut changes, "email", json!(cur.email), json!(email));
    diff(&mut changes, "phone", json!(cur.phone), json!(phone));
    diff(&mut changes, "source_id", json!(cur.source_id), json!(source_id));
    diff(&mut changes, "status", json!(cur.status), json!(status));
    diff(&mut changes, "estimated_value", json!(cur.estimated_value), json!(value));
    diff(&mut changes, "currency", json!(cur.currency), json!(currency));
    diff(&mut changes, "tags", json!(cur.tags), json!(tags));
    diff(&mut changes, "address", cur.address.clone(), address.clone());
    diff(&mut changes, "description", json!(cur.description), json!(description));
    diff(&mut changes, "lost_reason", json!(cur.lost_reason), json!(lost_reason));
    if changes.is_empty() {
        ctx.commit().await?;
        return Ok(Json(cur));
    }
    let n = sqlx::query(
        "UPDATE leads SET full_name = $3, company_name = $4, title = $5, email = $6, phone = $7, source_id = $8,
                status = $9, estimated_value = $10::numeric, currency = $11, tags = $12, address = $13,
                description = $14, lost_reason = $15, custom_data = $16
          WHERE id = $1 AND version = $2",
    )
    .bind(id)
    .bind(req.version)
    .bind(&full_name)
    .bind(&company_name)
    .bind(&title)
    .bind(&email)
    .bind(&phone)
    .bind(source_id)
    .bind(&status)
    .bind(&value)
    .bind(&currency)
    .bind(&tags)
    .bind(&address)
    .bind(&description)
    .bind(&lost_reason)
    .bind(&custom)
    .execute(ctx.tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(stale());
    }
    if status != cur.status {
        log_event(
            &mut ctx,
            Parent::Lead(id),
            "status_changed",
            &format!("Status changed from {} to {}", cur.status, status),
            json!({ "from": cur.status, "to": status, "reason": lost_reason }),
        )
        .await?;
    }
    rescore(&mut ctx, id).await?;
    let extra: &[&str] = if changes.contains_key("status") { &["status_changed"] } else { &[] };
    automation::emit_update(&mut ctx, "lead", id, &changes, extra).await?;
    ctx.audit(&meta, "crm.lead.updated", "lead", id, Value::Object(changes)).await?;
    let l = load(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(l))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct AssignLead {
    pub version: i32,
    /// The new owner; `null` returns the lead to the unassigned pool.
    pub owner_user_id: Option<Uuid>,
}

/// Change a lead's owner. The caller's `crm.leads.assign` must cover the
/// lead both where it is and where it goes.
#[utoipa::path(post, path = "/api/v1/leads/{id}/assign", tag = "crm", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)), request_body = AssignLead,
    responses((status = 200, body = Lead), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn assign(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<AssignLead>,
) -> AppResult<Json<Lead>> {
    let cur = load(&mut ctx, id).await?;
    ctx.principal.require_for(&CRM_LEADS_ASSIGN, &attrs(&cur))?;
    if cur.status == "converted" {
        return Err(AppError::Conflict("a converted lead can no longer be reassigned".into()));
    }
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
    let placed = RecordAttrs { owner_user_id: req.owner_user_id, branch_id, department_id };
    if req.owner_user_id.is_some() {
        ctx.principal.require_for(&CRM_LEADS_ASSIGN, &placed)?;
    }
    let n = sqlx::query(
        "UPDATE leads SET owner_user_id = $3, branch_id = $4, department_id = $5 WHERE id = $1 AND version = $2",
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
    let (event, body) = match req.owner_user_id {
        Some(_) => ("assigned", "Lead assigned"),
        None => ("unassigned", "Lead returned to the unassigned pool"),
    };
    log_event(&mut ctx, Parent::Lead(id), event, body, json!({ "from": cur.owner_user_id, "to": req.owner_user_id }))
        .await?;
    if req.owner_user_id.is_some() {
        automation::emit(&mut ctx, "lead", "assigned", id, &["owner_user_id".into()]).await?;
    }
    ctx.audit(
        &meta,
        "crm.lead.assigned",
        "lead",
        id,
        json!({ "owner_user_id": { "from": cur.owner_user_id, "to": req.owner_user_id } }),
    )
    .await?;
    let l = load(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(l))
}

#[utoipa::path(delete, path = "/api/v1/leads/{id}", tag = "crm", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    responses((status = 204), (status = 403), (status = 404)))]
pub async fn delete(mut ctx: CompanyCtx, meta: ClientMeta, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    let a = lead_attrs(&mut ctx, id).await?;
    ctx.principal.require_for(&CRM_LEADS_DELETE, &a)?;
    let name: String = sqlx::query_scalar("UPDATE leads SET deleted_at = now() WHERE id = $1 RETURNING full_name")
        .bind(id)
        .fetch_one(ctx.tx.conn())
        .await?;
    ctx.audit(&meta, "crm.lead.deleted", "lead", id, json!({ "full_name": name })).await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ConvertLead {
    pub version: i32,
    /// Attach to this existing customer instead of creating one.
    #[serde(default)]
    pub customer_id: Option<Uuid>,
    /// For a new customer: `individual` or `business` (default: business
    /// when the lead has a company name).
    #[serde(default)]
    pub kind: Option<String>,
    /// For a new customer; defaults to the company name or the person's name.
    #[serde(default)]
    pub display_name: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Converted {
    pub customer_id: Uuid,
    pub created: bool,
}

/// Convert an open lead into a customer (new or existing). For a business,
/// the lead's person becomes a contact; the lead's address and tags carry
/// over, and the lead's timeline stays visible on the customer.
#[utoipa::path(post, path = "/api/v1/leads/{id}/convert", tag = "crm", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)), request_body = ConvertLead,
    responses((status = 200, body = Converted), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn convert(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<ConvertLead>,
) -> AppResult<Json<Converted>> {
    let lead = load(&mut ctx, id).await?;
    ctx.principal.require_for(&CRM_LEADS_EDIT, &attrs(&lead))?;
    if lead.version != req.version {
        return Err(stale());
    }
    if !OPEN.contains(&lead.status.as_str()) {
        return Err(AppError::Conflict("only new, contacted or qualified leads can be converted".into()));
    }

    let (customer_id, created, kind) = match req.customer_id {
        Some(cid) => {
            let a = super::customer_attrs(&mut ctx, cid).await.map_err(|e| match e {
                AppError::NotFound => invalid("customer_id", "no such customer"),
                e => e,
            })?;
            ctx.principal.require_for(&CRM_CUSTOMERS_EDIT, &a)?;
            let kind: String = sqlx::query_scalar("SELECT kind FROM customers WHERE id = $1")
                .bind(cid)
                .fetch_one(ctx.tx.conn())
                .await?;
            if !lead.tags.is_empty() {
                sqlx::query(
                    "UPDATE customers SET tags = (SELECT coalesce(array_agg(DISTINCT t), '{}') FROM unnest(tags || $2) t)
                      WHERE id = $1 AND (SELECT count(DISTINCT t) FROM unnest(tags || $2) t) <= 20",
                )
                .bind(cid)
                .bind(&lead.tags)
                .execute(ctx.tx.conn())
                .await?;
            }
            (cid, false, kind)
        }
        None => {
            let kind = match req.kind.as_deref() {
                Some(k @ ("individual" | "business")) => k.to_owned(),
                Some(_) => return Err(invalid("kind", "must be individual or business")),
                None if lead.company_name.is_some() => "business".to_owned(),
                None => "individual".to_owned(),
            };
            let default_name = if kind == "business" {
                lead.company_name.clone().unwrap_or_else(|| lead.full_name.clone())
            } else {
                lead.full_name.clone()
            };
            let display_name = match req.display_name.as_deref() {
                Some(n) => clean_required("display_name", n, 200)?,
                None => default_name,
            };
            let placed = attrs(&lead);
            ctx.principal.require_for(&CRM_CUSTOMERS_CREATE, &placed)?;
            let individual = kind == "individual";
            let cid: Uuid = sqlx::query_scalar(
                "INSERT INTO customers (company_id, kind, display_name, email, phone, tags, source_id, lead_id,
                                        owner_user_id, branch_id, department_id, created_by)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12) RETURNING id",
            )
            .bind(ctx.company_id())
            .bind(&kind)
            .bind(&display_name)
            .bind(if individual { lead.email.clone() } else { None })
            .bind(if individual { lead.phone.clone() } else { None })
            .bind(&lead.tags)
            .bind(lead.source_id)
            .bind(id)
            .bind(lead.owner_user_id)
            .bind(lead.branch_id)
            .bind(lead.department_id)
            .bind(ctx.user.user_id)
            .fetch_one(ctx.tx.conn())
            .await?;
            if lead.address.as_object().is_some_and(|m| !m.is_empty()) {
                sqlx::query(
                    "INSERT INTO customer_addresses (company_id, customer_id, label, address, is_default)
                     VALUES ($1, $2, 'billing', $3, true)",
                )
                .bind(ctx.company_id())
                .bind(cid)
                .bind(&lead.address)
                .execute(ctx.tx.conn())
                .await?;
            }
            log_event(
                &mut ctx,
                Parent::Customer(cid),
                "created_from_lead",
                "Customer created from a lead",
                json!({ "lead_id": id }),
            )
            .await?;
            ctx.audit(
                &meta,
                "crm.customer.created",
                "customer",
                cid,
                json!({ "display_name": display_name, "lead_id": id }),
            )
            .await?;
            (cid, true, kind)
        }
    };

    if kind == "business" {
        let has_primary: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM customer_contacts WHERE customer_id = $1 AND is_primary)")
                .bind(customer_id)
                .fetch_one(ctx.tx.conn())
                .await?;
        sqlx::query(
            "INSERT INTO customer_contacts (company_id, customer_id, full_name, title, email, phone, is_primary)
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(ctx.company_id())
        .bind(customer_id)
        .bind(&lead.full_name)
        .bind(&lead.title)
        .bind(&lead.email)
        .bind(&lead.phone)
        .bind(!has_primary)
        .execute(ctx.tx.conn())
        .await?;
    }
    if !created {
        log_event(
            &mut ctx,
            Parent::Customer(customer_id),
            "lead_merged",
            "A lead was converted into this customer",
            json!({ "lead_id": id }),
        )
        .await?;
    }
    sqlx::query(
        "UPDATE leads SET status = 'converted', converted_customer_id = $2, converted_at = now(), lost_reason = NULL
          WHERE id = $1",
    )
    .bind(id)
    .bind(customer_id)
    .execute(ctx.tx.conn())
    .await?;
    log_event(
        &mut ctx,
        Parent::Lead(id),
        "converted",
        "Lead converted to a customer",
        json!({ "customer_id": customer_id, "from": lead.status }),
    )
    .await?;
    rescore(&mut ctx, id).await?;
    automation::emit(&mut ctx, "lead", "converted", id, &[]).await?;
    ctx.audit(&meta, "crm.lead.converted", "lead", id, json!({ "customer_id": customer_id, "new_customer": created }))
        .await?;
    ctx.commit().await?;
    Ok(Json(Converted { customer_id, created }))
}
