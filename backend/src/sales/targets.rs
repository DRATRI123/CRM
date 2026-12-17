//! Sales targets: an amount a person should sell in a period, and the
//! commission rate paid on what they reach. Achievement is computed live
//! from their confirmed and fulfilled orders in the target's currency.

use axum::{
    Json,
    extract::{Path, Query},
    http::StatusCode,
};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::{clean_percent, month_bounds, today};
use crate::{
    auth::invalid,
    authz::{
        RecordAttrs,
        catalog::{SALES_TARGETS_MANAGE, SALES_TARGETS_VIEW},
    },
    company::{CompanyCtx, clean_optional, diff, nullable, stale},
    crm::{clean_money, currency_or_default, owner_placement},
    error::{AppError, AppResult},
    http::client::ClientMeta,
};

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct SalesTarget {
    pub id: Uuid,
    pub user_id: Uuid,
    pub user_name: String,
    pub period_start: NaiveDate,
    pub period_end: NaiveDate,
    pub amount: String,
    pub currency: String,
    /// Percent of achieved sales paid as commission.
    pub commission_rate: String,
    pub note: Option<String>,
    /// Sum of the person's non-cancelled orders in the period (target currency).
    pub achieved: String,
    /// achieved ÷ amount × 100, one decimal.
    pub achieved_pct: String,
    /// achieved × commission rate.
    pub commission: String,
    pub orders_count: i64,
    /// Opportunities the person won in the period.
    pub won_count: i64,
    pub branch_id: Option<Uuid>,
    pub department_id: Option<Uuid>,
    pub version: i32,
    #[sqlx(skip)]
    pub can_manage: bool,
}

const SELECT: &str = "SELECT t.id, t.user_id, coalesce(u.display_name, u.full_name) AS user_name, t.period_start,
        t.period_end, t.amount::text AS amount, t.currency::text AS currency, t.commission_rate::text AS commission_rate,
        t.note, a.achieved::numeric(16,2)::text AS achieved,
        round(a.achieved * 100 / t.amount, 1)::text AS achieved_pct,
        round(a.achieved * t.commission_rate / 100, 2)::numeric(16,2)::text AS commission,
        a.orders_count,
        (SELECT count(*) FROM opportunities o
          WHERE o.owner_user_id = t.user_id AND o.status = 'won' AND o.deleted_at IS NULL
            AND o.closed_at >= t.period_start AND o.closed_at < t.period_end + 1) AS won_count,
        t.branch_id, t.department_id, t.version
   FROM sales_targets t
   JOIN users u ON u.id = t.user_id
   CROSS JOIN LATERAL (
       SELECT coalesce(sum(so.total), 0) AS achieved, count(so.id) AS orders_count
         FROM sales_orders so
        WHERE so.owner_user_id = t.user_id AND so.status <> 'cancelled' AND so.currency = t.currency
          AND so.order_date BETWEEN t.period_start AND t.period_end
   ) a";

fn attrs(t: &SalesTarget) -> RecordAttrs {
    RecordAttrs { owner_user_id: Some(t.user_id), branch_id: t.branch_id, department_id: t.department_id }
}

async fn load(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<SalesTarget> {
    let mut t: SalesTarget = sqlx::query_as(&format!("{SELECT} WHERE t.id = $1"))
        .bind(id)
        .fetch_optional(ctx.tx.conn())
        .await?
        .ok_or(AppError::NotFound)?;
    t.can_manage = ctx.principal.decide(&SALES_TARGETS_MANAGE).permits(&ctx.principal, &attrs(&t));
    Ok(t)
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct TargetQuery {
    /// Targets overlapping this range; defaults to the current month.
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
    pub user_id: Option<Uuid>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TargetList {
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub data: Vec<SalesTarget>,
    pub can_manage: bool,
}

#[utoipa::path(get, path = "/api/v1/sales-targets", tag = "sales", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), TargetQuery),
    responses((status = 200, body = TargetList), (status = 403), (status = 422)))]
pub async fn list(mut ctx: CompanyCtx, Query(q): Query<TargetQuery>) -> AppResult<Json<TargetList>> {
    let view = ctx.principal.decide(&SALES_TARGETS_VIEW);
    let manage = ctx.principal.decide(&SALES_TARGETS_MANAGE);
    if !view.is_allowed() && !manage.is_allowed() {
        return Err(AppError::Forbidden("missing permission `sales.targets.view`".into()));
    }
    let (from, to) = match (q.from, q.to) {
        (Some(f), Some(t)) => (f, t),
        (Some(f), None) => (f, month_bounds(f).1),
        (None, Some(t)) => (month_bounds(t).0, t),
        (None, None) => month_bounds(today(&mut ctx).await?),
    };
    if to < from || (to - from).num_days() > 400 {
        return Err(invalid("to", "the range must be at most about a year and end after it starts"));
    }
    let f_view = view.scope_filter(&ctx.principal);
    let f_manage = manage.scope_filter(&ctx.principal);
    let mut rows: Vec<SalesTarget> = sqlx::query_as(&format!(
        "{SELECT}
          WHERE t.period_start <= $4 AND t.period_end >= $3
            AND (app_scope_permits($1, t.user_id, t.branch_id, t.department_id)
                 OR app_scope_permits($2, t.user_id, t.branch_id, t.department_id))
            AND ($5::uuid IS NULL OR t.user_id = $5)
          ORDER BY t.period_start, user_name"
    ))
    .bind(&f_view)
    .bind(&f_manage)
    .bind(from)
    .bind(to)
    .bind(q.user_id)
    .fetch_all(ctx.tx.conn())
    .await?;
    for t in &mut rows {
        t.can_manage = manage.permits(&ctx.principal, &attrs(t));
    }
    let can_manage = manage.is_allowed();
    ctx.commit().await?;
    Ok(Json(TargetList { from, to, data: rows, can_manage }))
}

fn check_period(start: NaiveDate, end: NaiveDate) -> AppResult<()> {
    if end < start {
        return Err(invalid("period_end", "must not be before the start"));
    }
    if (end - start).num_days() > 366 {
        return Err(invalid("period_end", "a target period can be at most a year"));
    }
    Ok(())
}

fn amount(raw: &str) -> AppResult<String> {
    let a = clean_money("amount", raw)?.ok_or_else(|| invalid("amount", "is required"))?;
    if super::is_zero(&a) {
        return Err(invalid("amount", "must be greater than zero"));
    }
    Ok(a)
}

fn duplicate(e: sqlx::Error) -> AppError {
    match &e {
        sqlx::Error::Database(d) if d.is_unique_violation() => {
            AppError::Conflict("this person already has a target for exactly this period".into())
        }
        _ => e.into(),
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateTarget {
    pub user_id: Uuid,
    pub period_start: NaiveDate,
    pub period_end: NaiveDate,
    /// Decimal string, greater than zero.
    pub amount: String,
    #[serde(default)]
    pub currency: Option<String>,
    /// 0–100 percent, default 0.
    #[serde(default)]
    pub commission_rate: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
}

#[utoipa::path(post, path = "/api/v1/sales-targets", tag = "sales", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")), request_body = CreateTarget,
    responses((status = 201, body = SalesTarget), (status = 403), (status = 409), (status = 422)))]
pub async fn create(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Json(req): Json<CreateTarget>,
) -> AppResult<(StatusCode, Json<SalesTarget>)> {
    ctx.principal.require(&SALES_TARGETS_MANAGE)?;
    check_period(req.period_start, req.period_end)?;
    let amount = amount(&req.amount)?;
    let rate = clean_percent("commission_rate", req.commission_rate.as_deref())?;
    let currency = currency_or_default(&mut ctx, req.currency.as_deref()).await?;
    let note = clean_optional("note", req.note.as_deref().unwrap_or(""), 500)?;
    let (branch_id, department_id) = owner_placement(&mut ctx, "user_id", req.user_id).await?;
    ctx.principal.require_for(
        &SALES_TARGETS_MANAGE,
        &RecordAttrs { owner_user_id: Some(req.user_id), branch_id, department_id },
    )?;
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO sales_targets (company_id, user_id, period_start, period_end, amount, currency, commission_rate,
                                    note, branch_id, department_id, created_by)
         VALUES ($1, $2, $3, $4, $5::numeric, $6, $7::numeric, $8, $9, $10, $11) RETURNING id",
    )
    .bind(ctx.company_id())
    .bind(req.user_id)
    .bind(req.period_start)
    .bind(req.period_end)
    .bind(&amount)
    .bind(&currency)
    .bind(&rate)
    .bind(&note)
    .bind(branch_id)
    .bind(department_id)
    .bind(ctx.user.user_id)
    .fetch_one(ctx.tx.conn())
    .await
    .map_err(duplicate)?;
    ctx.audit(
        &meta,
        "sales.target.created",
        "sales_target",
        id,
        json!({ "user_id": req.user_id, "amount": amount, "commission_rate": rate,
                "period": [req.period_start, req.period_end] }),
    )
    .await?;
    let t = load(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(t)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateTarget {
    pub version: i32,
    #[serde(default)]
    pub period_start: Option<NaiveDate>,
    #[serde(default)]
    pub period_end: Option<NaiveDate>,
    #[serde(default)]
    pub amount: Option<String>,
    #[serde(default)]
    pub commission_rate: Option<String>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<String>)]
    pub note: Option<Option<String>>,
}

#[utoipa::path(patch, path = "/api/v1/sales-targets/{id}", tag = "sales", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)), request_body = UpdateTarget,
    responses((status = 200, body = SalesTarget), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn update(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<UpdateTarget>,
) -> AppResult<Json<SalesTarget>> {
    let cur = load(&mut ctx, id).await?;
    ctx.principal.require_for(&SALES_TARGETS_MANAGE, &attrs(&cur))?;
    if cur.version != req.version {
        return Err(stale());
    }
    let start = req.period_start.unwrap_or(cur.period_start);
    let end = req.period_end.unwrap_or(cur.period_end);
    check_period(start, end)?;
    let amount = match &req.amount {
        Some(a) => amount(a)?,
        None => cur.amount.clone(),
    };
    let rate = match &req.commission_rate {
        Some(r) => clean_percent("commission_rate", Some(r))?,
        None => cur.commission_rate.clone(),
    };
    let note = match &req.note {
        None => cur.note.clone(),
        Some(n) => clean_optional("note", n.as_deref().unwrap_or(""), 500)?,
    };
    let mut changes = Map::new();
    diff(&mut changes, "period_start", json!(cur.period_start), json!(start));
    diff(&mut changes, "period_end", json!(cur.period_end), json!(end));
    diff(&mut changes, "amount", json!(cur.amount), json!(amount));
    diff(&mut changes, "commission_rate", json!(cur.commission_rate), json!(rate));
    diff(&mut changes, "note", json!(cur.note), json!(note));
    if changes.is_empty() {
        ctx.commit().await?;
        return Ok(Json(cur));
    }
    let n = sqlx::query(
        "UPDATE sales_targets SET period_start = $3, period_end = $4, amount = $5::numeric,
                commission_rate = $6::numeric, note = $7
          WHERE id = $1 AND version = $2",
    )
    .bind(id)
    .bind(req.version)
    .bind(start)
    .bind(end)
    .bind(&amount)
    .bind(&rate)
    .bind(&note)
    .execute(ctx.tx.conn())
    .await
    .map_err(duplicate)?
    .rows_affected();
    if n == 0 {
        return Err(stale());
    }
    ctx.audit(&meta, "sales.target.updated", "sales_target", id, Value::Object(changes)).await?;
    let t = load(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(t))
}

#[utoipa::path(delete, path = "/api/v1/sales-targets/{id}", tag = "sales", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    responses((status = 204), (status = 403), (status = 404)))]
pub async fn delete(mut ctx: CompanyCtx, meta: ClientMeta, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    let cur = load(&mut ctx, id).await?;
    ctx.principal.require_for(&SALES_TARGETS_MANAGE, &attrs(&cur))?;
    sqlx::query("DELETE FROM sales_targets WHERE id = $1").bind(id).execute(ctx.tx.conn()).await?;
    ctx.audit(
        &meta,
        "sales.target.deleted",
        "sales_target",
        id,
        json!({ "user_id": cur.user_id, "amount": cur.amount }),
    )
    .await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
