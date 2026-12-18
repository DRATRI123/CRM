//! Customers (individuals and businesses), their contacts and addresses.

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
    Parent, check_source, clean_phone, clean_tags, customer_attrs, find_duplicates, like_pattern, log_event,
    owner_placement, paging, segments,
};
use crate::{
    auth::invalid,
    authz::{
        RecordAttrs,
        catalog::{
            CRM_CUSTOMERS_ASSIGN, CRM_CUSTOMERS_CREATE, CRM_CUSTOMERS_DELETE, CRM_CUSTOMERS_EDIT, CRM_CUSTOMERS_VIEW,
        },
    },
    automation,
    company::{CompanyCtx, clean_address, clean_email, clean_optional, clean_required, diff, nullable, stale},
    error::{AppError, AppResult},
    http::client::ClientMeta,
};

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct Customer {
    pub id: Uuid,
    /// `individual` or `business`.
    pub kind: String,
    pub display_name: String,
    pub legal_name: Option<String>,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub website: Option<String>,
    /// GSTIN / VAT / tax registration number.
    pub tax_id: Option<String>,
    pub industry: Option<String>,
    /// `active` or `inactive`.
    pub status: String,
    pub tags: Vec<String>,
    pub source_id: Option<Uuid>,
    pub source_name: Option<String>,
    /// The lead this customer was created from.
    pub lead_id: Option<Uuid>,
    pub owner_user_id: Option<Uuid>,
    pub owner_name: Option<String>,
    pub branch_id: Option<Uuid>,
    pub branch_name: Option<String>,
    pub department_id: Option<Uuid>,
    pub primary_contact: Option<String>,
    pub city: Option<String>,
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

const SELECT: &str = "SELECT c.id, c.kind, c.display_name, c.legal_name, c.email, c.phone, c.website, c.tax_id,
        c.industry, c.status, c.tags, c.source_id, s.name AS source_name, c.lead_id, c.owner_user_id,
        coalesce(u.display_name, u.full_name) AS owner_name, c.branch_id, b.name AS branch_name, c.department_id,
        (SELECT k.full_name FROM customer_contacts k WHERE k.customer_id = c.id ORDER BY k.is_primary DESC, k.created_at LIMIT 1) AS primary_contact,
        (SELECT a.address->>'city' FROM customer_addresses a WHERE a.customer_id = c.id ORDER BY a.is_default DESC, a.created_at LIMIT 1) AS city,
        c.last_activity_at, c.custom_data, c.created_at, c.updated_at, c.version
   FROM customers c
   LEFT JOIN lead_sources s ON s.id = c.source_id
   LEFT JOIN users u ON u.id = c.owner_user_id
   LEFT JOIN branches b ON b.id = c.branch_id";

fn attrs(c: &Customer) -> RecordAttrs {
    RecordAttrs { owner_user_id: c.owner_user_id, branch_id: c.branch_id, department_id: c.department_id }
}

fn annotate(ctx: &CompanyCtx, c: &mut Customer) {
    let a = attrs(c);
    c.can_edit = ctx.principal.decide(&CRM_CUSTOMERS_EDIT).permits(&ctx.principal, &a);
    c.can_assign = ctx.principal.decide(&CRM_CUSTOMERS_ASSIGN).permits(&ctx.principal, &a);
    c.can_delete = ctx.principal.decide(&CRM_CUSTOMERS_DELETE).permits(&ctx.principal, &a);
}

async fn load(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<Customer> {
    let mut c: Customer = sqlx::query_as(&format!("{SELECT} WHERE c.id = $1 AND c.deleted_at IS NULL"))
        .bind(id)
        .fetch_optional(ctx.tx.conn())
        .await?
        .ok_or(AppError::NotFound)?;
    annotate(ctx, &mut c);
    c.custom_refs = entity::refs(ctx, "customer", &c.custom_data).await?;
    Ok(c)
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct CustomerQuery {
    /// Name, legal name, email, phone or a contact's name/email/phone contains this.
    pub q: Option<String>,
    pub kind: Option<String>,
    /// `active` (default), `inactive` or `all`.
    pub status: Option<String>,
    /// A user id or `me`.
    pub owner: Option<String>,
    pub tag: Option<String>,
    /// Only customers in this saved segment.
    pub segment_id: Option<Uuid>,
    /// `name` (default), `recent` or `activity`.
    pub sort: Option<String>,
    /// Conditions on custom fields as a JSON list, e.g.
    /// `[{"field":"region","op":"eq","value":"west"}]`.
    pub custom: Option<String>,
    pub page: Option<i64>,
    pub per_page: Option<i64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CustomerPage {
    pub data: Vec<Customer>,
    pub total: i64,
    pub page: i64,
    pub per_page: i64,
}

/// Customers within the caller's `crm.customers.view` scope.
#[utoipa::path(get, path = "/api/v1/customers", tag = "crm", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), CustomerQuery),
    responses((status = 200, body = CustomerPage), (status = 403), (status = 404)))]
pub async fn list(mut ctx: CompanyCtx, Query(q): Query<CustomerQuery>) -> AppResult<Json<CustomerPage>> {
    ctx.principal.require(&CRM_CUSTOMERS_VIEW)?;
    let filter = ctx.principal.decide(&CRM_CUSTOMERS_VIEW).scope_filter(&ctx.principal);
    let status = q.status.as_deref().unwrap_or("active");
    if !["active", "inactive", "all"].contains(&status) {
        return Err(invalid("status", "must be active, inactive or all"));
    }
    if let Some(k) = q.kind.as_deref()
        && k != "individual"
        && k != "business"
    {
        return Err(invalid("kind", "must be individual or business"));
    }
    let owner = match q.owner.as_deref() {
        None | Some("") => None,
        Some("me") => Some(ctx.user.user_id),
        Some(s) => Some(Uuid::parse_str(s).map_err(|_| invalid("owner", "must be a user id or me"))?),
    };
    let order = match q.sort.as_deref().unwrap_or("name") {
        "name" => "lower(c.display_name), c.created_at DESC",
        "recent" => "c.created_at DESC",
        "activity" => "c.last_activity_at DESC NULLS LAST, lower(c.display_name)",
        _ => return Err(invalid("sort", "must be name, recent or activity")),
    };
    let criteria: Option<Value> = match q.segment_id {
        Some(sid) => Some(
            sqlx::query_scalar("SELECT criteria FROM crm_segments WHERE id = $1")
                .bind(sid)
                .fetch_optional(ctx.tx.conn())
                .await?
                .ok_or(AppError::NotFound)?,
        ),
        None => None,
    };
    let (page, per_page, offset) = paging(q.page, q.per_page);
    let tag = q.tag.as_deref().map(str::trim).filter(|t| !t.is_empty());
    let pattern = like_pattern(q.q.as_deref());
    let wh = format!(
        "c.deleted_at IS NULL
          AND app_scope_permits($1, c.owner_user_id, c.branch_id, c.department_id)
          AND ($2::text IS NULL OR c.display_name ILIKE $2 OR c.legal_name ILIKE $2 OR c.email ILIKE $2
               OR c.phone ILIKE $2 OR EXISTS (SELECT 1 FROM customer_contacts k WHERE k.customer_id = c.id
                  AND (k.full_name ILIKE $2 OR k.email ILIKE $2 OR k.phone ILIKE $2)))
          AND ($3 = 'all' OR c.status = $3)
          AND ($4::text IS NULL OR c.kind = $4)
          AND ($5::uuid IS NULL OR c.owner_user_id = $5)
          AND ($6::text IS NULL OR EXISTS (SELECT 1 FROM unnest(c.tags) t WHERE lower(t) = lower($6)))
          AND ($8::uuid[] IS NULL OR c.id = ANY($8))
          AND {}",
        segments::predicate(7)
    );
    let custom_ids = entity::filter_ids(&mut ctx, "customer", q.custom.as_deref()).await?;
    let total: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM customers c WHERE {wh}"))
        .bind(&filter)
        .bind(&pattern)
        .bind(status)
        .bind(&q.kind)
        .bind(owner)
        .bind(tag)
        .bind(&criteria)
        .bind(&custom_ids)
        .fetch_one(ctx.tx.conn())
        .await?;
    let mut rows: Vec<Customer> = sqlx::query_as(&format!("{SELECT} WHERE {wh} ORDER BY {order} LIMIT $9 OFFSET $10"))
        .bind(&filter)
        .bind(&pattern)
        .bind(status)
        .bind(&q.kind)
        .bind(owner)
        .bind(tag)
        .bind(&criteria)
        .bind(&custom_ids)
        .bind(per_page)
        .bind(offset)
        .fetch_all(ctx.tx.conn())
        .await?;
    for c in &mut rows {
        annotate(&ctx, c);
    }
    ctx.commit().await?;
    Ok(Json(CustomerPage { data: rows, total, page, per_page }))
}

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct Contact {
    pub id: Uuid,
    pub full_name: String,
    pub title: Option<String>,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub is_primary: bool,
    pub version: i32,
}

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct CustomerAddress {
    pub id: Uuid,
    /// `billing`, `shipping`, `office`, `home` or `other`.
    pub label: String,
    #[schema(value_type = Object)]
    pub address: Value,
    pub is_default: bool,
    pub version: i32,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CustomerDetail {
    #[serde(flatten)]
    pub customer: Customer,
    pub contacts: Vec<Contact>,
    pub addresses: Vec<CustomerAddress>,
    /// Leads converted into this customer.
    pub leads: Vec<LeadRef>,
}

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct LeadRef {
    pub id: Uuid,
    pub full_name: String,
    pub converted_at: Option<DateTime<Utc>>,
}

async fn detail(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<CustomerDetail> {
    let customer = load(ctx, id).await?;
    let contacts = sqlx::query_as(
        "SELECT id, full_name, title, email, phone, is_primary, version FROM customer_contacts
          WHERE customer_id = $1 ORDER BY is_primary DESC, lower(full_name)",
    )
    .bind(id)
    .fetch_all(ctx.tx.conn())
    .await?;
    let addresses = sqlx::query_as(
        "SELECT id, label, address, is_default, version FROM customer_addresses
          WHERE customer_id = $1 ORDER BY is_default DESC, created_at",
    )
    .bind(id)
    .fetch_all(ctx.tx.conn())
    .await?;
    let leads = sqlx::query_as(
        "SELECT id, full_name, converted_at FROM leads WHERE converted_customer_id = $1 AND deleted_at IS NULL
          ORDER BY converted_at",
    )
    .bind(id)
    .fetch_all(ctx.tx.conn())
    .await?;
    Ok(CustomerDetail { customer, contacts, addresses, leads })
}

#[utoipa::path(get, path = "/api/v1/customers/{id}", tag = "crm", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    responses((status = 200, body = CustomerDetail), (status = 403), (status = 404)))]
pub async fn get(mut ctx: CompanyCtx, Path(id): Path<Uuid>) -> AppResult<Json<CustomerDetail>> {
    let a = customer_attrs(&mut ctx, id).await?;
    ctx.principal.require_for(&CRM_CUSTOMERS_VIEW, &a)?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateCustomer {
    pub kind: String,
    pub display_name: String,
    #[serde(default)]
    pub legal_name: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub phone: Option<String>,
    #[serde(default)]
    pub website: Option<String>,
    #[serde(default)]
    pub tax_id: Option<String>,
    #[serde(default)]
    pub industry: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub source_id: Option<Uuid>,
    /// Defaults to the caller; anyone else needs `crm.customers.assign`.
    #[serde(default)]
    pub owner_user_id: Option<Uuid>,
    /// Optional first address (stored as the default billing address).
    #[serde(default)]
    #[schema(value_type = Option<Object>)]
    pub address: Option<Value>,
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

fn clean_website(v: &Option<String>) -> AppResult<Option<String>> {
    let Some(w) = opt("website", v, 200)? else { return Ok(None) };
    if w.contains(char::is_whitespace) || !w.contains('.') {
        return Err(invalid("website", "is not a valid web address"));
    }
    Ok(Some(w))
}

fn clean_tax_id(v: &Option<String>) -> AppResult<Option<String>> {
    let Some(t) = opt("tax_id", v, 32)? else { return Ok(None) };
    let t = t.to_uppercase();
    if !t.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '/') {
        return Err(invalid("tax_id", "use letters, digits, '-' or '/'"));
    }
    Ok(Some(t))
}

#[utoipa::path(post, path = "/api/v1/customers", tag = "crm", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")), request_body = CreateCustomer,
    responses((status = 201, body = CustomerDetail), (status = 403), (status = 409), (status = 422)))]
pub async fn create(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Json(req): Json<CreateCustomer>,
) -> AppResult<(StatusCode, Json<CustomerDetail>)> {
    let id = insert(&mut ctx, &meta, &req).await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(d)))
}

/// Validate and insert a customer (also used by imports); the caller commits.
pub async fn insert(ctx: &mut CompanyCtx, meta: &ClientMeta, req: &CreateCustomer) -> AppResult<Uuid> {
    ctx.principal.require(&CRM_CUSTOMERS_CREATE)?;
    if req.kind != "individual" && req.kind != "business" {
        return Err(invalid("kind", "must be individual or business"));
    }
    let display_name = clean_required("display_name", &req.display_name, 200)?;
    let legal_name = opt("legal_name", &req.legal_name, 200)?;
    let email = clean_email("email", req.email.as_deref().unwrap_or(""))?;
    let phone = clean_phone("phone", req.phone.as_deref().unwrap_or(""))?;
    let website = clean_website(&req.website)?;
    let tax_id = clean_tax_id(&req.tax_id)?;
    let industry = opt("industry", &req.industry, 80)?;
    let tags = clean_tags(&req.tags)?;
    let address = match &req.address {
        Some(a) => Some(clean_address(a)?).filter(|a| a.as_object().is_some_and(|m| !m.is_empty())),
        None => None,
    };
    check_source(ctx, req.source_id).await?;
    let owner = req.owner_user_id.unwrap_or(ctx.user.user_id);
    let (branch_id, department_id) = owner_placement(ctx, "owner_user_id", owner).await?;
    let placed = RecordAttrs { owner_user_id: Some(owner), branch_id, department_id };
    ctx.principal.require_for(&CRM_CUSTOMERS_CREATE, &placed)?;
    if owner != ctx.user.user_id {
        ctx.principal.require_for(&CRM_CUSTOMERS_ASSIGN, &placed)?;
    }
    if !req.allow_duplicate && !find_duplicates(ctx, email.as_deref(), phone.as_deref(), None).await?.is_empty() {
        return Err(AppError::Conflict(
            "a lead or customer with this email or phone already exists; review it or create anyway".into(),
        ));
    }
    let custom =
        entity::apply(ctx, "customer", &json!({}), Some(&req.custom.clone().unwrap_or_default()), None).await?;
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO customers (company_id, kind, display_name, legal_name, email, phone, website, tax_id, industry,
                                tags, source_id, owner_user_id, branch_id, department_id, created_by, custom_data)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16) RETURNING id",
    )
    .bind(ctx.company_id())
    .bind(&req.kind)
    .bind(&display_name)
    .bind(&legal_name)
    .bind(&email)
    .bind(&phone)
    .bind(&website)
    .bind(&tax_id)
    .bind(&industry)
    .bind(&tags)
    .bind(req.source_id)
    .bind(owner)
    .bind(branch_id)
    .bind(department_id)
    .bind(ctx.user.user_id)
    .bind(&custom)
    .fetch_one(ctx.tx.conn())
    .await?;
    if let Some(a) = &address {
        sqlx::query(
            "INSERT INTO customer_addresses (company_id, customer_id, label, address, is_default)
             VALUES ($1, $2, 'billing', $3, true)",
        )
        .bind(ctx.company_id())
        .bind(id)
        .bind(a)
        .execute(ctx.tx.conn())
        .await?;
    }
    log_event(ctx, Parent::Customer(id), "created", "Customer created", json!({})).await?;
    automation::emit(ctx, "customer", "created", id, &[]).await?;
    ctx.audit(meta, "crm.customer.created", "customer", id, json!({ "display_name": display_name, "kind": req.kind }))
        .await?;
    Ok(id)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateCustomer {
    pub version: i32,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<String>)]
    pub legal_name: Option<Option<String>>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<String>)]
    pub email: Option<Option<String>>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<String>)]
    pub phone: Option<Option<String>>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<String>)]
    pub website: Option<Option<String>>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<String>)]
    pub tax_id: Option<Option<String>>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<String>)]
    pub industry: Option<Option<String>>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<Uuid>)]
    pub source_id: Option<Option<Uuid>>,
    /// Custom field values to change, by key (`null` clears one); keys
    /// left out keep their values.
    #[serde(default)]
    #[schema(value_type = Option<Object>)]
    pub custom: Option<Map<String, Value>>,
}

#[utoipa::path(patch, path = "/api/v1/customers/{id}", tag = "crm", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)), request_body = UpdateCustomer,
    responses((status = 200, body = CustomerDetail), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn update(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<UpdateCustomer>,
) -> AppResult<Json<CustomerDetail>> {
    let cur = load(&mut ctx, id).await?;
    ctx.principal.require_for(&CRM_CUSTOMERS_EDIT, &attrs(&cur))?;
    if cur.version != req.version {
        return Err(stale());
    }
    let kind = match req.kind.as_deref() {
        None => cur.kind.clone(),
        Some(k @ ("individual" | "business")) => k.to_owned(),
        Some(_) => return Err(invalid("kind", "must be individual or business")),
    };
    let status = match req.status.as_deref() {
        None => cur.status.clone(),
        Some(s @ ("active" | "inactive")) => s.to_owned(),
        Some(_) => return Err(invalid("status", "must be active or inactive")),
    };
    let display_name = match &req.display_name {
        Some(n) => clean_required("display_name", n, 200)?,
        None => cur.display_name.clone(),
    };
    let pick = |v: &Option<Option<String>>, cur: &Option<String>| v.as_ref().map_or_else(|| cur.clone(), Clone::clone);
    let legal_name = opt("legal_name", &pick(&req.legal_name, &cur.legal_name), 200)?;
    let email = clean_email("email", pick(&req.email, &cur.email).as_deref().unwrap_or(""))?;
    let phone = clean_phone("phone", pick(&req.phone, &cur.phone).as_deref().unwrap_or(""))?;
    let website = clean_website(&pick(&req.website, &cur.website))?;
    let tax_id = clean_tax_id(&pick(&req.tax_id, &cur.tax_id))?;
    let industry = opt("industry", &pick(&req.industry, &cur.industry), 80)?;
    let tags = match &req.tags {
        Some(t) => clean_tags(t)?,
        None => cur.tags.clone(),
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
    let custom = entity::apply(&mut ctx, "customer", &cur.custom_data, req.custom.as_ref(), Some(id)).await?;
    let mut changes = Map::new();
    diff(&mut changes, "custom", cur.custom_data.clone(), custom.clone());
    diff(&mut changes, "kind", json!(cur.kind), json!(kind));
    diff(&mut changes, "display_name", json!(cur.display_name), json!(display_name));
    diff(&mut changes, "legal_name", json!(cur.legal_name), json!(legal_name));
    diff(&mut changes, "email", json!(cur.email), json!(email));
    diff(&mut changes, "phone", json!(cur.phone), json!(phone));
    diff(&mut changes, "website", json!(cur.website), json!(website));
    diff(&mut changes, "tax_id", json!(cur.tax_id), json!(tax_id));
    diff(&mut changes, "industry", json!(cur.industry), json!(industry));
    diff(&mut changes, "status", json!(cur.status), json!(status));
    diff(&mut changes, "tags", json!(cur.tags), json!(tags));
    diff(&mut changes, "source_id", json!(cur.source_id), json!(source_id));
    if !changes.is_empty() {
        let n = sqlx::query(
            "UPDATE customers SET kind = $3, display_name = $4, legal_name = $5, email = $6, phone = $7, website = $8,
                    tax_id = $9, industry = $10, status = $11, tags = $12, source_id = $13, custom_data = $14
              WHERE id = $1 AND version = $2",
        )
        .bind(id)
        .bind(req.version)
        .bind(&kind)
        .bind(&display_name)
        .bind(&legal_name)
        .bind(&email)
        .bind(&phone)
        .bind(&website)
        .bind(&tax_id)
        .bind(&industry)
        .bind(&status)
        .bind(&tags)
        .bind(source_id)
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
                Parent::Customer(id),
                "status_changed",
                &format!("Status changed from {} to {}", cur.status, status),
                json!({ "from": cur.status, "to": status }),
            )
            .await?;
        }
        automation::emit_update(&mut ctx, "customer", id, &changes, &[]).await?;
        ctx.audit(&meta, "crm.customer.updated", "customer", id, Value::Object(changes)).await?;
    }
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct AssignCustomer {
    pub version: i32,
    pub owner_user_id: Uuid,
}

#[utoipa::path(post, path = "/api/v1/customers/{id}/assign", tag = "crm", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)), request_body = AssignCustomer,
    responses((status = 200, body = CustomerDetail), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn assign(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<AssignCustomer>,
) -> AppResult<Json<CustomerDetail>> {
    let cur = load(&mut ctx, id).await?;
    ctx.principal.require_for(&CRM_CUSTOMERS_ASSIGN, &attrs(&cur))?;
    if cur.version != req.version {
        return Err(stale());
    }
    if Some(req.owner_user_id) != cur.owner_user_id {
        let (branch_id, department_id) = owner_placement(&mut ctx, "owner_user_id", req.owner_user_id).await?;
        let placed = RecordAttrs { owner_user_id: Some(req.owner_user_id), branch_id, department_id };
        ctx.principal.require_for(&CRM_CUSTOMERS_ASSIGN, &placed)?;
        let n = sqlx::query(
            "UPDATE customers SET owner_user_id = $3, branch_id = $4, department_id = $5 WHERE id = $1 AND version = $2",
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
        log_event(
            &mut ctx,
            Parent::Customer(id),
            "assigned",
            "Customer owner changed",
            json!({ "from": cur.owner_user_id, "to": req.owner_user_id }),
        )
        .await?;
        automation::emit(&mut ctx, "customer", "assigned", id, &["owner_user_id".into()]).await?;
        ctx.audit(
            &meta,
            "crm.customer.assigned",
            "customer",
            id,
            json!({ "owner_user_id": { "from": cur.owner_user_id, "to": req.owner_user_id } }),
        )
        .await?;
    }
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[utoipa::path(delete, path = "/api/v1/customers/{id}", tag = "crm", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    responses((status = 204), (status = 403), (status = 404)))]
pub async fn delete(mut ctx: CompanyCtx, meta: ClientMeta, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    let a = customer_attrs(&mut ctx, id).await?;
    ctx.principal.require_for(&CRM_CUSTOMERS_DELETE, &a)?;
    let name: String =
        sqlx::query_scalar("UPDATE customers SET deleted_at = now() WHERE id = $1 RETURNING display_name")
            .bind(id)
            .fetch_one(ctx.tx.conn())
            .await?;
    ctx.audit(&meta, "crm.customer.deleted", "customer", id, json!({ "display_name": name })).await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------
// Contacts
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize, ToSchema)]
pub struct ContactInput {
    pub full_name: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub phone: Option<String>,
    #[serde(default)]
    pub is_primary: bool,
    /// Required when updating.
    #[serde(default)]
    pub version: Option<i32>,
}

async fn editable(ctx: &mut CompanyCtx, customer_id: Uuid) -> AppResult<()> {
    let a = customer_attrs(ctx, customer_id).await?;
    ctx.principal.require_for(&CRM_CUSTOMERS_EDIT, &a)
}

struct CleanContact {
    full_name: String,
    title: Option<String>,
    email: Option<String>,
    phone: Option<String>,
}

fn clean_contact(req: &ContactInput) -> AppResult<CleanContact> {
    Ok(CleanContact {
        full_name: clean_required("full_name", &req.full_name, 200)?,
        title: opt("title", &req.title, 120)?,
        email: clean_email("email", req.email.as_deref().unwrap_or(""))?,
        phone: clean_phone("phone", req.phone.as_deref().unwrap_or(""))?,
    })
}

#[utoipa::path(post, path = "/api/v1/customers/{id}/contacts", tag = "crm", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)), request_body = ContactInput,
    responses((status = 201, body = CustomerDetail), (status = 403), (status = 404), (status = 422)))]
pub async fn add_contact(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<ContactInput>,
) -> AppResult<(StatusCode, Json<CustomerDetail>)> {
    editable(&mut ctx, id).await?;
    let c = clean_contact(&req)?;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM customer_contacts WHERE customer_id = $1")
        .bind(id)
        .fetch_one(ctx.tx.conn())
        .await?;
    if count >= 100 {
        return Err(invalid("full_name", "a customer can have at most 100 contacts"));
    }
    let primary = req.is_primary || count == 0;
    if primary {
        sqlx::query("UPDATE customer_contacts SET is_primary = false WHERE customer_id = $1 AND is_primary")
            .bind(id)
            .execute(ctx.tx.conn())
            .await?;
    }
    let cid: Uuid = sqlx::query_scalar(
        "INSERT INTO customer_contacts (company_id, customer_id, full_name, title, email, phone, is_primary)
         VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id",
    )
    .bind(ctx.company_id())
    .bind(id)
    .bind(&c.full_name)
    .bind(&c.title)
    .bind(&c.email)
    .bind(&c.phone)
    .bind(primary)
    .fetch_one(ctx.tx.conn())
    .await?;
    log_event(&mut ctx, Parent::Customer(id), "contact_added", "Contact added", json!({ "name": c.full_name })).await?;
    ctx.audit(&meta, "crm.contact.created", "customer", id, json!({ "contact_id": cid, "full_name": c.full_name }))
        .await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(d)))
}

#[utoipa::path(patch, path = "/api/v1/customers/{id}/contacts/{contact_id}", tag = "crm", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path), ("contact_id" = Uuid, Path)),
    request_body = ContactInput,
    responses((status = 200, body = CustomerDetail), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn update_contact(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path((id, contact_id)): Path<(Uuid, Uuid)>,
    Json(req): Json<ContactInput>,
) -> AppResult<Json<CustomerDetail>> {
    editable(&mut ctx, id).await?;
    let version = req.version.ok_or_else(|| invalid("version", "is required"))?;
    let c = clean_contact(&req)?;
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM customer_contacts WHERE id = $1 AND customer_id = $2)")
            .bind(contact_id)
            .bind(id)
            .fetch_one(ctx.tx.conn())
            .await?;
    if !exists {
        return Err(AppError::NotFound);
    }
    if req.is_primary {
        sqlx::query(
            "UPDATE customer_contacts SET is_primary = false WHERE customer_id = $1 AND is_primary AND id <> $2",
        )
        .bind(id)
        .bind(contact_id)
        .execute(ctx.tx.conn())
        .await?;
    }
    let n = sqlx::query(
        "UPDATE customer_contacts SET full_name = $3, title = $4, email = $5, phone = $6,
                is_primary = is_primary OR $7
          WHERE id = $1 AND version = $2",
    )
    .bind(contact_id)
    .bind(version)
    .bind(&c.full_name)
    .bind(&c.title)
    .bind(&c.email)
    .bind(&c.phone)
    .bind(req.is_primary)
    .execute(ctx.tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(stale());
    }
    ctx.audit(
        &meta,
        "crm.contact.updated",
        "customer",
        id,
        json!({ "contact_id": contact_id, "full_name": c.full_name }),
    )
    .await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[utoipa::path(delete, path = "/api/v1/customers/{id}/contacts/{contact_id}", tag = "crm", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path), ("contact_id" = Uuid, Path)),
    responses((status = 200, body = CustomerDetail), (status = 403), (status = 404)))]
pub async fn delete_contact(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path((id, contact_id)): Path<(Uuid, Uuid)>,
) -> AppResult<Json<CustomerDetail>> {
    editable(&mut ctx, id).await?;
    let row: Option<(String, bool)> = sqlx::query_as(
        "DELETE FROM customer_contacts WHERE id = $1 AND customer_id = $2 RETURNING full_name, is_primary",
    )
    .bind(contact_id)
    .bind(id)
    .fetch_optional(ctx.tx.conn())
    .await?;
    let (name, was_primary) = row.ok_or(AppError::NotFound)?;
    if was_primary {
        sqlx::query(
            "UPDATE customer_contacts SET is_primary = true
              WHERE id = (SELECT id FROM customer_contacts WHERE customer_id = $1 ORDER BY created_at LIMIT 1)",
        )
        .bind(id)
        .execute(ctx.tx.conn())
        .await?;
    }
    log_event(&mut ctx, Parent::Customer(id), "contact_removed", "Contact removed", json!({ "name": name })).await?;
    ctx.audit(&meta, "crm.contact.deleted", "customer", id, json!({ "contact_id": contact_id, "full_name": name }))
        .await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

// ---------------------------------------------------------------------------
// Addresses
// ---------------------------------------------------------------------------

pub const ADDRESS_LABELS: [&str; 5] = ["billing", "shipping", "office", "home", "other"];

#[derive(Debug, Deserialize, ToSchema)]
pub struct AddressInput {
    pub label: String,
    #[schema(value_type = Object)]
    pub address: Value,
    #[serde(default)]
    pub is_default: bool,
    /// Required when updating.
    #[serde(default)]
    pub version: Option<i32>,
}

fn clean_addr(req: &AddressInput) -> AppResult<Value> {
    if !ADDRESS_LABELS.contains(&req.label.as_str()) {
        return Err(invalid("label", "must be billing, shipping, office, home or other"));
    }
    let a = clean_address(&req.address)?;
    let filled = ["line1", "city"].iter().all(|k| a.get(*k).is_some());
    if !filled {
        return Err(invalid("address", "needs at least the first line and the city"));
    }
    Ok(a)
}

#[utoipa::path(post, path = "/api/v1/customers/{id}/addresses", tag = "crm", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)), request_body = AddressInput,
    responses((status = 201, body = CustomerDetail), (status = 403), (status = 404), (status = 422)))]
pub async fn add_address(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<AddressInput>,
) -> AppResult<(StatusCode, Json<CustomerDetail>)> {
    editable(&mut ctx, id).await?;
    let a = clean_addr(&req)?;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM customer_addresses WHERE customer_id = $1")
        .bind(id)
        .fetch_one(ctx.tx.conn())
        .await?;
    if count >= 20 {
        return Err(invalid("address", "a customer can have at most 20 addresses"));
    }
    let default = req.is_default || count == 0;
    if default {
        sqlx::query("UPDATE customer_addresses SET is_default = false WHERE customer_id = $1 AND is_default")
            .bind(id)
            .execute(ctx.tx.conn())
            .await?;
    }
    let aid: Uuid = sqlx::query_scalar(
        "INSERT INTO customer_addresses (company_id, customer_id, label, address, is_default)
         VALUES ($1, $2, $3, $4, $5) RETURNING id",
    )
    .bind(ctx.company_id())
    .bind(id)
    .bind(&req.label)
    .bind(&a)
    .bind(default)
    .fetch_one(ctx.tx.conn())
    .await?;
    ctx.audit(&meta, "crm.address.created", "customer", id, json!({ "address_id": aid, "label": req.label })).await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(d)))
}

#[utoipa::path(patch, path = "/api/v1/customers/{id}/addresses/{address_id}", tag = "crm", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path), ("address_id" = Uuid, Path)),
    request_body = AddressInput,
    responses((status = 200, body = CustomerDetail), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn update_address(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path((id, address_id)): Path<(Uuid, Uuid)>,
    Json(req): Json<AddressInput>,
) -> AppResult<Json<CustomerDetail>> {
    editable(&mut ctx, id).await?;
    let version = req.version.ok_or_else(|| invalid("version", "is required"))?;
    let a = clean_addr(&req)?;
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM customer_addresses WHERE id = $1 AND customer_id = $2)")
            .bind(address_id)
            .bind(id)
            .fetch_one(ctx.tx.conn())
            .await?;
    if !exists {
        return Err(AppError::NotFound);
    }
    if req.is_default {
        sqlx::query(
            "UPDATE customer_addresses SET is_default = false WHERE customer_id = $1 AND is_default AND id <> $2",
        )
        .bind(id)
        .bind(address_id)
        .execute(ctx.tx.conn())
        .await?;
    }
    let n = sqlx::query(
        "UPDATE customer_addresses SET label = $3, address = $4, is_default = is_default OR $5
          WHERE id = $1 AND version = $2",
    )
    .bind(address_id)
    .bind(version)
    .bind(&req.label)
    .bind(&a)
    .bind(req.is_default)
    .execute(ctx.tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(stale());
    }
    ctx.audit(&meta, "crm.address.updated", "customer", id, json!({ "address_id": address_id, "label": req.label }))
        .await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[utoipa::path(delete, path = "/api/v1/customers/{id}/addresses/{address_id}", tag = "crm", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path), ("address_id" = Uuid, Path)),
    responses((status = 200, body = CustomerDetail), (status = 403), (status = 404)))]
pub async fn delete_address(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path((id, address_id)): Path<(Uuid, Uuid)>,
) -> AppResult<Json<CustomerDetail>> {
    editable(&mut ctx, id).await?;
    let row: Option<bool> =
        sqlx::query_scalar("DELETE FROM customer_addresses WHERE id = $1 AND customer_id = $2 RETURNING is_default")
            .bind(address_id)
            .bind(id)
            .fetch_optional(ctx.tx.conn())
            .await?;
    let was_default = row.ok_or(AppError::NotFound)?;
    if was_default {
        sqlx::query(
            "UPDATE customer_addresses SET is_default = true
              WHERE id = (SELECT id FROM customer_addresses WHERE customer_id = $1 ORDER BY created_at LIMIT 1)",
        )
        .bind(id)
        .execute(ctx.tx.conn())
        .await?;
    }
    ctx.audit(&meta, "crm.address.deleted", "customer", id, json!({ "address_id": address_id })).await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}
