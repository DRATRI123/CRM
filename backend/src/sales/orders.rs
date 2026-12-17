//! Sales orders: confirmed sales, either converted from a quotation or
//! entered directly. A confirmed order is fulfilled or cancelled; orders
//! are never deleted.

use axum::{
    Json,
    extract::{Path, Query},
    http::StatusCode,
};
use chrono::{DateTime, Datelike, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::{
    lines::{self, Doc, Line, LineInput},
    quotations::{bill_to, resolve_parties},
    today,
};
use crate::{
    auth::invalid,
    authz::{
        RecordAttrs,
        catalog::{SALES_ORDERS_CREATE, SALES_ORDERS_EDIT, SALES_ORDERS_VIEW},
    },
    company::{CompanyCtx, clean_optional, diff, nullable, stale},
    crm::{Parent, currency_or_default, like_pattern, log_event, owner_placement, paging},
    error::{AppError, AppResult},
    http::client::ClientMeta,
};

pub const STATUSES: [&str; 3] = ["confirmed", "fulfilled", "cancelled"];

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct SalesOrder {
    pub id: Uuid,
    pub number: String,
    pub customer_id: Uuid,
    pub customer_name: String,
    pub quotation_id: Option<Uuid>,
    pub quotation_number: Option<String>,
    pub opportunity_id: Option<Uuid>,
    pub opportunity_title: Option<String>,
    /// `confirmed`, `fulfilled` or `cancelled`.
    pub status: String,
    pub order_date: NaiveDate,
    pub delivery_date: Option<NaiveDate>,
    pub currency: String,
    pub subtotal: String,
    pub discount_total: String,
    pub tax_total: String,
    pub total: String,
    pub notes: Option<String>,
    pub fulfilled_at: Option<DateTime<Utc>>,
    pub cancelled_at: Option<DateTime<Utc>>,
    pub cancel_reason: Option<String>,
    pub owner_user_id: Option<Uuid>,
    pub owner_name: Option<String>,
    pub branch_id: Option<Uuid>,
    pub department_id: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub version: i32,
    #[sqlx(skip)]
    pub can_edit: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SalesOrderDetail {
    #[serde(flatten)]
    pub order: SalesOrder,
    pub lines: Vec<Line>,
    #[schema(value_type = Object)]
    pub bill_to: Value,
}

const SELECT: &str = "SELECT so.id, so.number, so.customer_id, c.display_name AS customer_name, so.quotation_id,
        q.number AS quotation_number, so.opportunity_id, o.title AS opportunity_title, so.status, so.order_date,
        so.delivery_date, so.currency::text AS currency, so.subtotal::text AS subtotal,
        so.discount_total::text AS discount_total, so.tax_total::text AS tax_total, so.total::text AS total, so.notes,
        so.fulfilled_at, so.cancelled_at, so.cancel_reason, so.owner_user_id,
        coalesce(u.display_name, u.full_name) AS owner_name, so.branch_id, so.department_id, so.created_at,
        so.updated_at, so.version
   FROM sales_orders so
   JOIN customers c ON c.id = so.customer_id
   LEFT JOIN quotations q ON q.id = so.quotation_id
   LEFT JOIN opportunities o ON o.id = so.opportunity_id
   LEFT JOIN users u ON u.id = so.owner_user_id";

fn attrs(o: &SalesOrder) -> RecordAttrs {
    RecordAttrs { owner_user_id: o.owner_user_id, branch_id: o.branch_id, department_id: o.department_id }
}

async fn load(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<SalesOrder> {
    let mut o: SalesOrder = sqlx::query_as(&format!("{SELECT} WHERE so.id = $1"))
        .bind(id)
        .fetch_optional(ctx.tx.conn())
        .await?
        .ok_or(AppError::NotFound)?;
    o.can_edit =
        o.status == "confirmed" && ctx.principal.decide(&SALES_ORDERS_EDIT).permits(&ctx.principal, &attrs(&o));
    Ok(o)
}

async fn detail(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<SalesOrderDetail> {
    let order = load(ctx, id).await?;
    let lines = lines::load(ctx, Doc::Order, id).await?;
    let bill_to = bill_to(ctx, order.customer_id).await?;
    Ok(SalesOrderDetail { order, lines, bill_to })
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct OrderQuery {
    /// Number or customer name contains this text.
    pub q: Option<String>,
    /// A status or `all` (default).
    pub status: Option<String>,
    pub customer_id: Option<Uuid>,
    pub opportunity_id: Option<Uuid>,
    /// A user id or `me`.
    pub owner: Option<String>,
    /// Order date from (inclusive).
    pub from: Option<NaiveDate>,
    /// Order date to (inclusive).
    pub to: Option<NaiveDate>,
    pub page: Option<i64>,
    pub per_page: Option<i64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SalesOrderPage {
    pub data: Vec<SalesOrder>,
    pub total: i64,
    pub page: i64,
    pub per_page: i64,
}

#[utoipa::path(get, path = "/api/v1/sales-orders", tag = "sales", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), OrderQuery),
    responses((status = 200, body = SalesOrderPage), (status = 403), (status = 422)))]
pub async fn list(mut ctx: CompanyCtx, Query(q): Query<OrderQuery>) -> AppResult<Json<SalesOrderPage>> {
    ctx.principal.require(&SALES_ORDERS_VIEW)?;
    let filter = ctx.principal.decide(&SALES_ORDERS_VIEW).scope_filter(&ctx.principal);
    let status = q.status.as_deref().unwrap_or("all");
    if status != "all" && !STATUSES.contains(&status) {
        return Err(invalid("status", "unknown status"));
    }
    let owner = match q.owner.as_deref() {
        None | Some("") => None,
        Some("me") => Some(ctx.user.user_id),
        Some(s) => Some(Uuid::parse_str(s).map_err(|_| invalid("owner", "must be a user id or me"))?),
    };
    let (page, per_page, offset) = paging(q.page, q.per_page);
    let pattern = like_pattern(q.q.as_deref());
    let wh = "app_scope_permits($1, so.owner_user_id, so.branch_id, so.department_id)
          AND ($2::text IS NULL OR so.number ILIKE $2 OR c.display_name ILIKE $2)
          AND ($3 = 'all' OR so.status = $3)
          AND ($4::uuid IS NULL OR so.customer_id = $4)
          AND ($5::uuid IS NULL OR so.opportunity_id = $5)
          AND ($6::uuid IS NULL OR so.owner_user_id = $6)
          AND ($7::date IS NULL OR so.order_date >= $7)
          AND ($8::date IS NULL OR so.order_date <= $8)";
    let total: i64 = sqlx::query_scalar(&format!(
        "SELECT count(*) FROM sales_orders so JOIN customers c ON c.id = so.customer_id WHERE {wh}"
    ))
    .bind(&filter)
    .bind(&pattern)
    .bind(status)
    .bind(q.customer_id)
    .bind(q.opportunity_id)
    .bind(owner)
    .bind(q.from)
    .bind(q.to)
    .fetch_one(ctx.tx.conn())
    .await?;
    let mut rows: Vec<SalesOrder> =
        sqlx::query_as(&format!("{SELECT} WHERE {wh} ORDER BY so.order_date DESC, so.number DESC LIMIT $9 OFFSET $10"))
            .bind(&filter)
            .bind(&pattern)
            .bind(status)
            .bind(q.customer_id)
            .bind(q.opportunity_id)
            .bind(owner)
            .bind(q.from)
            .bind(q.to)
            .bind(per_page)
            .bind(offset)
            .fetch_all(ctx.tx.conn())
            .await?;
    let edit = ctx.principal.decide(&SALES_ORDERS_EDIT);
    for o in &mut rows {
        o.can_edit = o.status == "confirmed" && edit.permits(&ctx.principal, &attrs(o));
    }
    ctx.commit().await?;
    Ok(Json(SalesOrderPage { data: rows, total, page, per_page }))
}

#[utoipa::path(get, path = "/api/v1/sales-orders/{id}", tag = "sales", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    responses((status = 200, body = SalesOrderDetail), (status = 403), (status = 404)))]
pub async fn get(mut ctx: CompanyCtx, Path(id): Path<Uuid>) -> AppResult<Json<SalesOrderDetail>> {
    let d = detail(&mut ctx, id).await?;
    ctx.principal.require_for(&SALES_ORDERS_VIEW, &attrs(&d.order))?;
    ctx.commit().await?;
    Ok(Json(d))
}

fn notes(v: Option<&str>) -> AppResult<Option<String>> {
    clean_optional("notes", v.unwrap_or(""), 4000)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateOrder {
    #[serde(default)]
    pub customer_id: Option<Uuid>,
    #[serde(default)]
    pub opportunity_id: Option<Uuid>,
    /// Defaults to today (company time).
    #[serde(default)]
    pub order_date: Option<NaiveDate>,
    #[serde(default)]
    pub delivery_date: Option<NaiveDate>,
    #[serde(default)]
    pub currency: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    /// At least one line.
    pub lines: Vec<LineInput>,
}

/// Record a confirmed order directly (without a quotation).
#[utoipa::path(post, path = "/api/v1/sales-orders", tag = "sales", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")), request_body = CreateOrder,
    responses((status = 201, body = SalesOrderDetail), (status = 403), (status = 422)))]
pub async fn create(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Json(req): Json<CreateOrder>,
) -> AppResult<(StatusCode, Json<SalesOrderDetail>)> {
    ctx.principal.require(&SALES_ORDERS_CREATE)?;
    let lines = lines::clean(&req.lines)?;
    if lines.is_empty() {
        return Err(invalid("lines", "add at least one line"));
    }
    let customer = resolve_parties(&mut ctx, req.customer_id, req.opportunity_id).await?;
    let order_date = match req.order_date {
        Some(d) => d,
        None => today(&mut ctx).await?,
    };
    if let Some(d) = req.delivery_date
        && d < order_date
    {
        return Err(invalid("delivery_date", "must not be before the order date"));
    }
    let currency = currency_or_default(&mut ctx, req.currency.as_deref()).await?;
    let notes = notes(req.notes.as_deref())?;
    let owner = ctx.user.user_id;
    let (branch_id, department_id) = owner_placement(&mut ctx, "owner_user_id", owner).await?;
    ctx.principal
        .require_for(&SALES_ORDERS_CREATE, &RecordAttrs { owner_user_id: Some(owner), branch_id, department_id })?;
    let (id, number): (Uuid, String) = sqlx::query_as(
        "INSERT INTO sales_orders (company_id, number, customer_id, opportunity_id, order_date, delivery_date,
                                   currency, notes, owner_user_id, branch_id, department_id, created_by)
         VALUES ($1, app_next_document_number('sales_order', 'SO', $2), $3, $4, $5, $6, $7, $8, $9, $10, $11, $9)
         RETURNING id, number",
    )
    .bind(ctx.company_id())
    .bind(order_date.year())
    .bind(customer)
    .bind(req.opportunity_id)
    .bind(order_date)
    .bind(req.delivery_date)
    .bind(&currency)
    .bind(&notes)
    .bind(owner)
    .bind(branch_id)
    .bind(department_id)
    .fetch_one(ctx.tx.conn())
    .await?;
    lines::replace(&mut ctx, Doc::Order, id, &lines).await?;
    if let Some(o) = req.opportunity_id {
        log_event(
            &mut ctx,
            Parent::Opportunity(o),
            "order_created",
            &format!("Sales order {number} created"),
            json!({ "order_id": id, "number": number }),
        )
        .await?;
    }
    ctx.audit(&meta, "sales.order.created", "sales_order", id, json!({ "number": number })).await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(d)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateOrder {
    pub version: i32,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<NaiveDate>)]
    pub delivery_date: Option<Option<NaiveDate>>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<String>)]
    pub notes: Option<Option<String>>,
    /// Replaces every line when present (at least one).
    #[serde(default)]
    pub lines: Option<Vec<LineInput>>,
}

/// Edit a confirmed order's delivery date, notes or lines.
#[utoipa::path(patch, path = "/api/v1/sales-orders/{id}", tag = "sales", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)), request_body = UpdateOrder,
    responses((status = 200, body = SalesOrderDetail), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn update(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<UpdateOrder>,
) -> AppResult<Json<SalesOrderDetail>> {
    let cur = load(&mut ctx, id).await?;
    ctx.principal.require_for(&SALES_ORDERS_EDIT, &attrs(&cur))?;
    if cur.version != req.version {
        return Err(stale());
    }
    if cur.status != "confirmed" {
        return Err(AppError::Conflict(format!("a {} order can no longer be changed", cur.status)));
    }
    let delivery = req.delivery_date.unwrap_or(cur.delivery_date);
    if let Some(d) = delivery
        && d < cur.order_date
    {
        return Err(invalid("delivery_date", "must not be before the order date"));
    }
    let notes = match &req.notes {
        None => cur.notes.clone(),
        Some(n) => notes(n.as_deref())?,
    };
    let new_lines = req.lines.as_deref().map(lines::clean).transpose()?;
    if new_lines.as_ref().is_some_and(Vec::is_empty) {
        return Err(invalid("lines", "an order needs at least one line"));
    }
    let mut changes = Map::new();
    diff(&mut changes, "delivery_date", json!(cur.delivery_date), json!(delivery));
    diff(&mut changes, "notes", json!(cur.notes), json!(notes));
    let n = sqlx::query("UPDATE sales_orders SET delivery_date = $3, notes = $4 WHERE id = $1 AND version = $2")
        .bind(id)
        .bind(req.version)
        .bind(delivery)
        .bind(&notes)
        .execute(ctx.tx.conn())
        .await?
        .rows_affected();
    if n == 0 {
        return Err(stale());
    }
    if let Some(l) = &new_lines {
        lines::replace(&mut ctx, Doc::Order, id, l).await?;
        changes.insert("lines".into(), json!(l.len()));
    }
    let d = detail(&mut ctx, id).await?;
    diff(&mut changes, "total", json!(cur.total), json!(d.order.total));
    ctx.audit(&meta, "sales.order.updated", "sales_order", id, Value::Object(changes)).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct OrderStatus {
    pub version: i32,
    /// `fulfilled` or `cancelled` (from confirmed).
    pub status: String,
    /// Required when cancelling.
    #[serde(default)]
    pub reason: Option<String>,
}

#[utoipa::path(post, path = "/api/v1/sales-orders/{id}/status", tag = "sales", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)), request_body = OrderStatus,
    responses((status = 200, body = SalesOrderDetail), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn set_status(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<OrderStatus>,
) -> AppResult<Json<SalesOrderDetail>> {
    let cur = load(&mut ctx, id).await?;
    ctx.principal.require_for(&SALES_ORDERS_EDIT, &attrs(&cur))?;
    if cur.version != req.version {
        return Err(stale());
    }
    if !matches!(req.status.as_str(), "fulfilled" | "cancelled") {
        return Err(invalid("status", "must be fulfilled or cancelled"));
    }
    if cur.status != "confirmed" {
        return Err(AppError::Conflict(format!("a {} order cannot change status", cur.status)));
    }
    let reason = if req.status == "cancelled" {
        Some(
            clean_optional("reason", req.reason.as_deref().unwrap_or(""), 500)?
                .ok_or_else(|| invalid("reason", "say why the order is cancelled"))?,
        )
    } else {
        None
    };
    let n = sqlx::query(
        "UPDATE sales_orders SET status = $3,
                fulfilled_at = CASE WHEN $3 = 'fulfilled' THEN now() END,
                cancelled_at = CASE WHEN $3 = 'cancelled' THEN now() END,
                cancel_reason = $4
          WHERE id = $1 AND version = $2",
    )
    .bind(id)
    .bind(req.version)
    .bind(&req.status)
    .bind(&reason)
    .execute(ctx.tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(stale());
    }
    if let Some(o) = cur.opportunity_id {
        log_event(
            &mut ctx,
            Parent::Opportunity(o),
            &format!("order_{}", req.status),
            &format!("Sales order {} {}", cur.number, req.status),
            json!({ "order_id": id, "number": cur.number, "reason": reason }),
        )
        .await?;
    }
    ctx.audit(&meta, "sales.order.status", "sales_order", id, json!({ "to": req.status, "reason": reason })).await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}
