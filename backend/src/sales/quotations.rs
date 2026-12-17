//! Quotations: numbered offers to a customer. Drafts are editable; a sent
//! quotation is answered (accepted / declined) or revised back to draft,
//! and becomes a sales order on conversion.

use axum::{
    Json,
    extract::{Path, Query},
    http::StatusCode,
};
use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::{
    lines::{self, Doc, Line, LineInput},
    opportunities, opportunity_attrs, today,
};
use crate::{
    auth::invalid,
    authz::{
        RecordAttrs,
        catalog::{
            CRM_CUSTOMERS_VIEW, SALES_OPPORTUNITIES_VIEW, SALES_ORDERS_CREATE, SALES_QUOTES_CREATE,
            SALES_QUOTES_DELETE, SALES_QUOTES_EDIT, SALES_QUOTES_VIEW,
        },
    },
    company::{CompanyCtx, clean_optional, diff, nullable, stale},
    crm::{Parent, currency_or_default, customer_attrs, like_pattern, log_event, owner_placement, paging},
    error::{AppError, AppResult},
    http::client::ClientMeta,
};

pub const STATUSES: [&str; 4] = ["draft", "sent", "accepted", "declined"];

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct Quotation {
    pub id: Uuid,
    pub number: String,
    pub customer_id: Uuid,
    pub customer_name: String,
    pub opportunity_id: Option<Uuid>,
    pub opportunity_title: Option<String>,
    /// `draft`, `sent`, `accepted` or `declined`.
    pub status: String,
    /// Sent and past its validity date.
    pub expired: bool,
    pub issue_date: NaiveDate,
    pub valid_until: NaiveDate,
    pub currency: String,
    pub subtotal: String,
    pub discount_total: String,
    pub tax_total: String,
    pub total: String,
    pub notes: Option<String>,
    pub terms: Option<String>,
    pub sent_at: Option<DateTime<Utc>>,
    pub decided_at: Option<DateTime<Utc>>,
    /// The sales order made from this quotation, if any.
    pub order_id: Option<Uuid>,
    pub order_number: Option<String>,
    pub owner_user_id: Option<Uuid>,
    pub owner_name: Option<String>,
    pub branch_id: Option<Uuid>,
    pub department_id: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub version: i32,
    #[sqlx(skip)]
    pub can_edit: bool,
    #[sqlx(skip)]
    pub can_delete: bool,
    #[sqlx(skip)]
    pub can_convert: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct QuotationDetail {
    #[serde(flatten)]
    pub quotation: Quotation,
    pub lines: Vec<Line>,
    /// Customer billing address (default address), for printing.
    #[schema(value_type = Object)]
    pub bill_to: Value,
}

const SELECT: &str = "SELECT q.id, q.number, q.customer_id, c.display_name AS customer_name, q.opportunity_id,
        o.title AS opportunity_title, q.status, (q.status = 'sent' AND q.valid_until < $0) AS expired,
        q.issue_date, q.valid_until, q.currency::text AS currency, q.subtotal::text AS subtotal,
        q.discount_total::text AS discount_total, q.tax_total::text AS tax_total, q.total::text AS total, q.notes,
        q.terms, q.sent_at, q.decided_at, so.id AS order_id, so.number AS order_number, q.owner_user_id,
        coalesce(u.display_name, u.full_name) AS owner_name, q.branch_id, q.department_id, q.created_at,
        q.updated_at, q.version
   FROM quotations q
   JOIN customers c ON c.id = q.customer_id
   LEFT JOIN opportunities o ON o.id = q.opportunity_id
   LEFT JOIN sales_orders so ON so.quotation_id = q.id
   LEFT JOIN users u ON u.id = q.owner_user_id";

/// `SELECT` with today's date (for `expired`) bound at `$n`.
fn select(n: usize) -> String {
    SELECT.replace("$0", &format!("${n}::date"))
}

fn attrs(q: &Quotation) -> RecordAttrs {
    RecordAttrs { owner_user_id: q.owner_user_id, branch_id: q.branch_id, department_id: q.department_id }
}

fn annotate(ctx: &CompanyCtx, q: &mut Quotation) {
    let a = attrs(q);
    q.can_edit = ctx.principal.decide(&SALES_QUOTES_EDIT).permits(&ctx.principal, &a);
    q.can_delete = q.status == "draft" && ctx.principal.decide(&SALES_QUOTES_DELETE).permits(&ctx.principal, &a);
    q.can_convert = q.order_id.is_none()
        && matches!(q.status.as_str(), "sent" | "accepted")
        && ctx.principal.decide(&SALES_ORDERS_CREATE).is_allowed();
}

async fn load(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<Quotation> {
    let today = today(ctx).await?;
    let mut q: Quotation = sqlx::query_as(&format!("{} WHERE q.id = $1 AND q.deleted_at IS NULL", select(2)))
        .bind(id)
        .bind(today)
        .fetch_optional(ctx.tx.conn())
        .await?
        .ok_or(AppError::NotFound)?;
    annotate(ctx, &mut q);
    Ok(q)
}

async fn detail(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<QuotationDetail> {
    let quotation = load(ctx, id).await?;
    let lines = lines::load(ctx, Doc::Quotation, id).await?;
    let bill_to = bill_to(ctx, quotation.customer_id).await?;
    Ok(QuotationDetail { quotation, lines, bill_to })
}

/// The customer's name, tax id and default address for a printed document.
pub async fn bill_to(ctx: &mut CompanyCtx, customer_id: Uuid) -> AppResult<Value> {
    Ok(sqlx::query_scalar(
        "SELECT jsonb_build_object('name', coalesce(c.legal_name, c.display_name), 'tax_id', c.tax_id,
                                   'email', c.email, 'phone', c.phone,
                                   'address', (SELECT to_jsonb(a) - 'company_id' - 'customer_id' - 'version'
                                                 FROM customer_addresses a WHERE a.customer_id = c.id
                                                ORDER BY a.is_default DESC, a.created_at LIMIT 1))
           FROM customers c WHERE c.id = $1",
    )
    .bind(customer_id)
    .fetch_one(ctx.tx.conn())
    .await?)
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct QuotationQuery {
    /// Number or customer name contains this text.
    pub q: Option<String>,
    /// A status, `expired`, `open` (draft or sent) or `all` (default).
    pub status: Option<String>,
    pub customer_id: Option<Uuid>,
    pub opportunity_id: Option<Uuid>,
    /// A user id or `me`.
    pub owner: Option<String>,
    pub page: Option<i64>,
    pub per_page: Option<i64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct QuotationPage {
    pub data: Vec<Quotation>,
    pub total: i64,
    pub page: i64,
    pub per_page: i64,
}

#[utoipa::path(get, path = "/api/v1/quotations", tag = "sales", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), QuotationQuery),
    responses((status = 200, body = QuotationPage), (status = 403), (status = 422)))]
pub async fn list(mut ctx: CompanyCtx, Query(q): Query<QuotationQuery>) -> AppResult<Json<QuotationPage>> {
    ctx.principal.require(&SALES_QUOTES_VIEW)?;
    let filter = ctx.principal.decide(&SALES_QUOTES_VIEW).scope_filter(&ctx.principal);
    let status = q.status.as_deref().unwrap_or("all");
    if !STATUSES.contains(&status) && !["expired", "open", "all"].contains(&status) {
        return Err(invalid("status", "unknown status"));
    }
    let owner = match q.owner.as_deref() {
        None | Some("") => None,
        Some("me") => Some(ctx.user.user_id),
        Some(s) => Some(Uuid::parse_str(s).map_err(|_| invalid("owner", "must be a user id or me"))?),
    };
    let today = today(&mut ctx).await?;
    let (page, per_page, offset) = paging(q.page, q.per_page);
    let pattern = like_pattern(q.q.as_deref());
    let wh = "q.deleted_at IS NULL
          AND app_scope_permits($2, q.owner_user_id, q.branch_id, q.department_id)
          AND ($3::text IS NULL OR q.number ILIKE $3 OR c.display_name ILIKE $3)
          AND CASE $4 WHEN 'all' THEN true
                      WHEN 'open' THEN q.status IN ('draft', 'sent') AND NOT (q.status = 'sent' AND q.valid_until < $1)
                      WHEN 'expired' THEN q.status = 'sent' AND q.valid_until < $1
                      WHEN 'sent' THEN q.status = 'sent' AND q.valid_until >= $1
                      ELSE q.status = $4 END
          AND ($5::uuid IS NULL OR q.customer_id = $5)
          AND ($6::uuid IS NULL OR q.opportunity_id = $6)
          AND ($7::uuid IS NULL OR q.owner_user_id = $7)";
    let total: i64 = sqlx::query_scalar(&format!(
        "SELECT count(*) FROM quotations q JOIN customers c ON c.id = q.customer_id WHERE {wh}"
    ))
    .bind(today)
    .bind(&filter)
    .bind(&pattern)
    .bind(status)
    .bind(q.customer_id)
    .bind(q.opportunity_id)
    .bind(owner)
    .fetch_one(ctx.tx.conn())
    .await?;
    let mut rows: Vec<Quotation> = sqlx::query_as(&format!(
        "{} WHERE {wh} ORDER BY q.issue_date DESC, q.number DESC LIMIT $8 OFFSET $9",
        select(1)
    ))
    .bind(today)
    .bind(&filter)
    .bind(&pattern)
    .bind(status)
    .bind(q.customer_id)
    .bind(q.opportunity_id)
    .bind(owner)
    .bind(per_page)
    .bind(offset)
    .fetch_all(ctx.tx.conn())
    .await?;
    for r in &mut rows {
        annotate(&ctx, r);
    }
    ctx.commit().await?;
    Ok(Json(QuotationPage { data: rows, total, page, per_page }))
}

#[utoipa::path(get, path = "/api/v1/quotations/{id}", tag = "sales", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    responses((status = 200, body = QuotationDetail), (status = 403), (status = 404)))]
pub async fn get(mut ctx: CompanyCtx, Path(id): Path<Uuid>) -> AppResult<Json<QuotationDetail>> {
    let d = detail(&mut ctx, id).await?;
    ctx.principal.require_for(&SALES_QUOTES_VIEW, &attrs(&d.quotation))?;
    ctx.commit().await?;
    Ok(Json(d))
}

/// Resolve and check the customer and opportunity of a document: the
/// opportunity's customer is used when none is named, and they must match.
pub async fn resolve_parties(
    ctx: &mut CompanyCtx,
    customer_id: Option<Uuid>,
    opportunity_id: Option<Uuid>,
) -> AppResult<Uuid> {
    let mut customer = customer_id;
    if let Some(o) = opportunity_id {
        let a = opportunity_attrs(ctx, o).await.map_err(|_| invalid("opportunity_id", "unknown opportunity"))?;
        ctx.principal.require_for(&SALES_OPPORTUNITIES_VIEW, &a)?;
        let oc: Option<Uuid> = sqlx::query_scalar("SELECT customer_id FROM opportunities WHERE id = $1")
            .bind(o)
            .fetch_one(ctx.tx.conn())
            .await?;
        match (customer, oc) {
            (None, Some(c)) => customer = Some(c),
            (Some(c), Some(oc)) if c != oc => {
                return Err(invalid("opportunity_id", "belongs to a different customer"));
            }
            _ => {}
        }
    }
    let customer = customer.ok_or_else(|| invalid("customer_id", "is required"))?;
    let a = customer_attrs(ctx, customer).await.map_err(|_| invalid("customer_id", "unknown customer"))?;
    ctx.principal.require_for(&CRM_CUSTOMERS_VIEW, &a)?;
    Ok(customer)
}

fn text(field: &str, v: Option<&str>) -> AppResult<Option<String>> {
    clean_optional(field, v.unwrap_or(""), 4000)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateQuotation {
    /// Optional when the opportunity has a customer.
    #[serde(default)]
    pub customer_id: Option<Uuid>,
    #[serde(default)]
    pub opportunity_id: Option<Uuid>,
    /// Defaults to today (company time).
    #[serde(default)]
    pub issue_date: Option<NaiveDate>,
    /// Defaults to 30 days after the issue date.
    #[serde(default)]
    pub valid_until: Option<NaiveDate>,
    #[serde(default)]
    pub currency: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub terms: Option<String>,
    #[serde(default)]
    pub lines: Vec<LineInput>,
}

fn check_dates(issue: NaiveDate, valid: NaiveDate) -> AppResult<()> {
    if valid < issue {
        return Err(invalid("valid_until", "must not be before the issue date"));
    }
    if valid - issue > Duration::days(366) {
        return Err(invalid("valid_until", "must be within a year of the issue date"));
    }
    Ok(())
}

#[utoipa::path(post, path = "/api/v1/quotations", tag = "sales", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")), request_body = CreateQuotation,
    responses((status = 201, body = QuotationDetail), (status = 403), (status = 422)))]
pub async fn create(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Json(req): Json<CreateQuotation>,
) -> AppResult<(StatusCode, Json<QuotationDetail>)> {
    ctx.principal.require(&SALES_QUOTES_CREATE)?;
    let lines = lines::clean(&req.lines)?;
    let customer = resolve_parties(&mut ctx, req.customer_id, req.opportunity_id).await?;
    let issue = match req.issue_date {
        Some(d) => d,
        None => today(&mut ctx).await?,
    };
    let valid = req.valid_until.unwrap_or(issue + Duration::days(30));
    check_dates(issue, valid)?;
    let currency = currency_or_default(&mut ctx, req.currency.as_deref()).await?;
    let notes = text("notes", req.notes.as_deref())?;
    let terms = text("terms", req.terms.as_deref())?;
    let owner = ctx.user.user_id;
    let (branch_id, department_id) = owner_placement(&mut ctx, "owner_user_id", owner).await?;
    ctx.principal
        .require_for(&SALES_QUOTES_CREATE, &RecordAttrs { owner_user_id: Some(owner), branch_id, department_id })?;
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO quotations (company_id, number, customer_id, opportunity_id, issue_date, valid_until, currency,
                                 notes, terms, owner_user_id, branch_id, department_id, created_by)
         VALUES ($1, app_next_document_number('quotation', 'Q', $2), $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $10)
         RETURNING id",
    )
    .bind(ctx.company_id())
    .bind(issue.year())
    .bind(customer)
    .bind(req.opportunity_id)
    .bind(issue)
    .bind(valid)
    .bind(&currency)
    .bind(&notes)
    .bind(&terms)
    .bind(owner)
    .bind(branch_id)
    .bind(department_id)
    .fetch_one(ctx.tx.conn())
    .await?;
    lines::replace(&mut ctx, Doc::Quotation, id, &lines).await?;
    let d = detail(&mut ctx, id).await?;
    if let Some(o) = req.opportunity_id {
        log_event(
            &mut ctx,
            Parent::Opportunity(o),
            "quote_created",
            &format!("Quotation {} drafted", d.quotation.number),
            json!({ "quotation_id": id, "number": d.quotation.number }),
        )
        .await?;
    }
    ctx.audit(&meta, "sales.quotation.created", "quotation", id, json!({ "number": d.quotation.number })).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(d)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateQuotation {
    pub version: i32,
    #[serde(default)]
    pub customer_id: Option<Uuid>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<Uuid>)]
    pub opportunity_id: Option<Option<Uuid>>,
    #[serde(default)]
    pub issue_date: Option<NaiveDate>,
    #[serde(default)]
    pub valid_until: Option<NaiveDate>,
    #[serde(default)]
    pub currency: Option<String>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<String>)]
    pub notes: Option<Option<String>>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<String>)]
    pub terms: Option<Option<String>>,
    /// Replaces every line when present.
    #[serde(default)]
    pub lines: Option<Vec<LineInput>>,
}

/// Edit a draft quotation (revise a sent one back to draft first).
#[utoipa::path(patch, path = "/api/v1/quotations/{id}", tag = "sales", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)), request_body = UpdateQuotation,
    responses((status = 200, body = QuotationDetail), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn update(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<UpdateQuotation>,
) -> AppResult<Json<QuotationDetail>> {
    let cur = load(&mut ctx, id).await?;
    ctx.principal.require_for(&SALES_QUOTES_EDIT, &attrs(&cur))?;
    if cur.version != req.version {
        return Err(stale());
    }
    if cur.status != "draft" {
        return Err(AppError::Conflict("only draft quotations can be edited; revise it to a draft first".into()));
    }
    let opportunity = req.opportunity_id.unwrap_or(cur.opportunity_id);
    let customer = if req.customer_id.is_some() || opportunity != cur.opportunity_id {
        resolve_parties(&mut ctx, Some(req.customer_id.unwrap_or(cur.customer_id)), opportunity).await?
    } else {
        cur.customer_id
    };
    let issue = req.issue_date.unwrap_or(cur.issue_date);
    let valid = req.valid_until.unwrap_or(cur.valid_until);
    check_dates(issue, valid)?;
    let currency = match &req.currency {
        Some(c) => currency_or_default(&mut ctx, Some(c)).await?,
        None => cur.currency.clone(),
    };
    let notes = match &req.notes {
        None => cur.notes.clone(),
        Some(n) => text("notes", n.as_deref())?,
    };
    let terms = match &req.terms {
        None => cur.terms.clone(),
        Some(t) => text("terms", t.as_deref())?,
    };
    let new_lines = req.lines.as_deref().map(lines::clean).transpose()?;
    let mut changes = Map::new();
    diff(&mut changes, "customer_id", json!(cur.customer_id), json!(customer));
    diff(&mut changes, "opportunity_id", json!(cur.opportunity_id), json!(opportunity));
    diff(&mut changes, "issue_date", json!(cur.issue_date), json!(issue));
    diff(&mut changes, "valid_until", json!(cur.valid_until), json!(valid));
    diff(&mut changes, "currency", json!(cur.currency), json!(currency));
    diff(&mut changes, "notes", json!(cur.notes), json!(notes));
    diff(&mut changes, "terms", json!(cur.terms), json!(terms));
    let n = sqlx::query(
        "UPDATE quotations SET customer_id = $3, opportunity_id = $4, issue_date = $5, valid_until = $6,
                currency = $7, notes = $8, terms = $9
          WHERE id = $1 AND version = $2",
    )
    .bind(id)
    .bind(req.version)
    .bind(customer)
    .bind(opportunity)
    .bind(issue)
    .bind(valid)
    .bind(&currency)
    .bind(&notes)
    .bind(&terms)
    .execute(ctx.tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(stale());
    }
    if let Some(l) = &new_lines {
        lines::replace(&mut ctx, Doc::Quotation, id, l).await?;
        changes.insert("lines".into(), json!(l.len()));
    }
    let d = detail(&mut ctx, id).await?;
    diff(&mut changes, "total", json!(cur.total), json!(d.quotation.total));
    ctx.audit(&meta, "sales.quotation.updated", "quotation", id, Value::Object(changes)).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct QuotationStatus {
    pub version: i32,
    /// `sent` (from draft), `accepted` / `declined` (from sent) or `draft`
    /// (revise a sent or declined quotation).
    pub status: String,
}

/// Is this status change allowed?
pub fn transition_allowed(from: &str, to: &str) -> bool {
    matches!((from, to), ("draft", "sent") | ("sent", "accepted" | "declined" | "draft") | ("declined", "draft"))
}

#[utoipa::path(post, path = "/api/v1/quotations/{id}/status", tag = "sales", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)), request_body = QuotationStatus,
    responses((status = 200, body = QuotationDetail), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn set_status(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<QuotationStatus>,
) -> AppResult<Json<QuotationDetail>> {
    let cur = load(&mut ctx, id).await?;
    ctx.principal.require_for(&SALES_QUOTES_EDIT, &attrs(&cur))?;
    if cur.version != req.version {
        return Err(stale());
    }
    if !STATUSES.contains(&req.status.as_str()) {
        return Err(invalid("status", "unknown status"));
    }
    if !transition_allowed(&cur.status, &req.status) {
        return Err(AppError::Conflict(format!("a {} quotation cannot become {}", cur.status, req.status)));
    }
    if req.status == "sent" && lines::count(&mut ctx, Doc::Quotation, id).await? == 0 {
        return Err(invalid("status", "add at least one line before sending"));
    }
    if req.status == "accepted" && cur.expired {
        return Err(AppError::Conflict("this quotation has expired; revise it and send it again".into()));
    }
    let n = sqlx::query(
        "UPDATE quotations SET status = $3,
                sent_at = CASE WHEN $3 = 'sent' THEN now() WHEN $3 = 'draft' THEN NULL ELSE sent_at END,
                decided_at = CASE WHEN $3 IN ('accepted', 'declined') THEN now() ELSE NULL END
          WHERE id = $1 AND version = $2",
    )
    .bind(id)
    .bind(req.version)
    .bind(&req.status)
    .execute(ctx.tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(stale());
    }
    if let Some(o) = cur.opportunity_id {
        let verb = match req.status.as_str() {
            "sent" => "sent",
            "accepted" => "accepted",
            "declined" => "declined",
            _ => "revised",
        };
        log_event(
            &mut ctx,
            Parent::Opportunity(o),
            &format!("quote_{verb}"),
            &format!("Quotation {} {verb}", cur.number),
            json!({ "quotation_id": id, "number": cur.number }),
        )
        .await?;
    }
    ctx.audit(&meta, "sales.quotation.status", "quotation", id, json!({ "from": cur.status, "to": req.status }))
        .await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ConvertQuotation {
    pub version: i32,
    /// Also close the linked opportunity as won (default true).
    #[serde(default = "yes")]
    pub win_opportunity: bool,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Serialize, ToSchema)]
pub struct OrderCreated {
    pub order_id: Uuid,
    pub number: String,
}

/// Turn a sent or accepted quotation into a confirmed sales order with the
/// same lines. The quotation becomes accepted.
#[utoipa::path(post, path = "/api/v1/quotations/{id}/order", tag = "sales", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)), request_body = ConvertQuotation,
    responses((status = 201, body = OrderCreated), (status = 403), (status = 404), (status = 409)))]
pub async fn convert(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<ConvertQuotation>,
) -> AppResult<(StatusCode, Json<OrderCreated>)> {
    let cur = load(&mut ctx, id).await?;
    ctx.principal.require_for(&SALES_QUOTES_EDIT, &attrs(&cur))?;
    ctx.principal.require_for(&SALES_ORDERS_CREATE, &attrs(&cur))?;
    if cur.version != req.version {
        return Err(stale());
    }
    if cur.order_id.is_some() {
        return Err(AppError::Conflict("this quotation already has a sales order".into()));
    }
    if !matches!(cur.status.as_str(), "sent" | "accepted") || cur.expired {
        return Err(AppError::Conflict("only sent (unexpired) or accepted quotations become orders".into()));
    }
    let today = today(&mut ctx).await?;
    let (order_id, number): (Uuid, String) = sqlx::query_as(
        "INSERT INTO sales_orders (company_id, number, customer_id, quotation_id, opportunity_id, order_date,
                                   currency, notes, owner_user_id, branch_id, department_id, created_by)
         SELECT company_id, app_next_document_number('sales_order', 'SO', $2), customer_id, id, opportunity_id, $3,
                currency, notes, owner_user_id, branch_id, department_id, $4
           FROM quotations WHERE id = $1
         RETURNING id, number",
    )
    .bind(id)
    .bind(today.year())
    .bind(today)
    .bind(ctx.user.user_id)
    .fetch_one(ctx.tx.conn())
    .await?;
    lines::copy_quote_to_order(&mut ctx, id, order_id).await?;
    sqlx::query("UPDATE quotations SET status = 'accepted', decided_at = coalesce(decided_at, now()) WHERE id = $1")
        .bind(id)
        .execute(ctx.tx.conn())
        .await?;
    if let Some(o) = cur.opportunity_id {
        log_event(
            &mut ctx,
            Parent::Opportunity(o),
            "order_created",
            &format!("Sales order {number} created from {}", cur.number),
            json!({ "order_id": order_id, "number": number, "quotation_id": id }),
        )
        .await?;
        if req.win_opportunity {
            opportunities::mark_won(&mut ctx, o, &format!("Won with sales order {number}")).await?;
        }
    }
    ctx.audit(&meta, "sales.quotation.converted", "quotation", id, json!({ "order_id": order_id, "number": number }))
        .await?;
    ctx.audit(&meta, "sales.order.created", "sales_order", order_id, json!({ "number": number, "quotation_id": id }))
        .await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(OrderCreated { order_id, number })))
}

/// Delete a draft quotation (its number is not reused).
#[utoipa::path(delete, path = "/api/v1/quotations/{id}", tag = "sales", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    responses((status = 204), (status = 403), (status = 404), (status = 409)))]
pub async fn delete(mut ctx: CompanyCtx, meta: ClientMeta, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    let cur = load(&mut ctx, id).await?;
    ctx.principal.require_for(&SALES_QUOTES_DELETE, &attrs(&cur))?;
    if cur.status != "draft" {
        return Err(AppError::Conflict("only draft quotations can be deleted".into()));
    }
    sqlx::query("UPDATE quotations SET deleted_at = now() WHERE id = $1").bind(id).execute(ctx.tx.conn()).await?;
    ctx.audit(&meta, "sales.quotation.deleted", "quotation", id, json!({ "number": cur.number })).await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotation_status_transitions() {
        assert!(transition_allowed("draft", "sent"));
        assert!(transition_allowed("sent", "accepted"));
        assert!(transition_allowed("sent", "declined"));
        assert!(transition_allowed("sent", "draft"));
        assert!(transition_allowed("declined", "draft"));
        assert!(!transition_allowed("draft", "accepted"));
        assert!(!transition_allowed("accepted", "draft"));
        assert!(!transition_allowed("accepted", "declined"));
        assert!(!transition_allowed("draft", "draft"));
    }
}
