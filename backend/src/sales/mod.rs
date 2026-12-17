//! Sales: pipelines and stages, opportunities on a board, quotations and
//! sales orders with priced lines, and targets with commission.
//!
//! Money is handled as decimal strings end to end and computed in
//! PostgreSQL `numeric`, so totals never pick up floating-point error.

pub mod lines;
pub mod opportunities;
pub mod orders;
pub mod pipelines;
pub mod quotations;
pub mod targets;

use axum::Json;
use chrono::{Datelike, NaiveDate};
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    auth::invalid,
    authz::{
        RecordAttrs,
        catalog::{SALES_OPPORTUNITIES_VIEW, SALES_ORDERS_VIEW, SALES_QUOTES_VIEW},
    },
    company::CompanyCtx,
    error::{AppError, AppResult},
};

/// A non-negative decimal with at most `whole` integer digits and `frac`
/// decimals, normalised (e.g. `"1,250.5"` → `"1250.50"` for `frac = 2`).
pub fn clean_decimal(field: &str, raw: &str, whole_digits: usize, frac_digits: usize) -> AppResult<Option<String>> {
    let s = raw.trim().replace(',', "");
    if s.is_empty() {
        return Ok(None);
    }
    let (whole, frac) = s.split_once('.').unwrap_or((&s, ""));
    let ok = !whole.is_empty()
        && whole.len() <= whole_digits
        && whole.bytes().all(|b| b.is_ascii_digit())
        && frac.len() <= frac_digits
        && frac.bytes().all(|b| b.is_ascii_digit());
    if !ok {
        return Err(invalid(field, &format!("must be a number with at most {frac_digits} decimals")));
    }
    let whole = whole.trim_start_matches('0');
    let whole = if whole.is_empty() { "0" } else { whole };
    Ok(Some(if frac_digits == 0 { whole.to_owned() } else { format!("{whole}.{frac:0<frac_digits$}") }))
}

/// A percentage from 0 to 100 with up to two decimals; empty means `0.00`.
pub fn clean_percent(field: &str, raw: Option<&str>) -> AppResult<String> {
    let v = clean_decimal(field, raw.unwrap_or(""), 3, 2)?.unwrap_or_else(|| "0.00".into());
    let (whole, frac) = v.split_once('.').unwrap_or((&v, "00"));
    let whole: u32 = whole.parse().unwrap_or(u32::MAX);
    if whole > 100 || (whole == 100 && frac != "00") {
        return Err(invalid(field, "must be between 0 and 100"));
    }
    Ok(v)
}

/// True when a normalised decimal string is zero.
pub fn is_zero(v: &str) -> bool {
    v.bytes().all(|b| b == b'0' || b == b'.')
}

/// The company's current local date.
pub async fn today(ctx: &mut CompanyCtx) -> AppResult<NaiveDate> {
    Ok(crate::hr::local_now(ctx).await?.date())
}

/// First and last day of the month containing `d`.
pub fn month_bounds(d: NaiveDate) -> (NaiveDate, NaiveDate) {
    let start = d.with_day(1).unwrap_or(d);
    let next = if start.month() == 12 {
        NaiveDate::from_ymd_opt(start.year() + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(start.year(), start.month() + 1, 1)
    };
    (start, next.and_then(|n| n.pred_opt()).unwrap_or(start))
}

/// Ownership attributes of a live opportunity.
pub async fn opportunity_attrs(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<RecordAttrs> {
    let row: Option<(Option<Uuid>, Option<Uuid>, Option<Uuid>)> = sqlx::query_as(
        "SELECT owner_user_id, branch_id, department_id FROM opportunities WHERE id = $1 AND deleted_at IS NULL",
    )
    .bind(id)
    .fetch_optional(ctx.tx.conn())
    .await?;
    let (owner_user_id, branch_id, department_id) = row.ok_or(AppError::NotFound)?;
    Ok(RecordAttrs { owner_user_id, branch_id, department_id })
}

/// The company's currency.
pub async fn company_currency(ctx: &mut CompanyCtx) -> AppResult<String> {
    crate::crm::currency_or_default(ctx, None).await
}

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct ClosingSoon {
    pub id: Uuid,
    pub title: String,
    pub customer_name: Option<String>,
    pub stage_name: String,
    pub amount: String,
    pub currency: String,
    pub probability: i16,
    pub expected_close_date: Option<NaiveDate>,
}

/// Headline sales figures within what the caller may see. Amounts count
/// records in the company currency only.
#[derive(Debug, Serialize, ToSchema)]
pub struct SalesSummary {
    pub currency: String,
    pub period_start: NaiveDate,
    pub period_end: NaiveDate,
    pub can_view_opportunities: bool,
    pub can_view_quotes: bool,
    pub can_view_orders: bool,
    pub open_count: i64,
    pub open_value: String,
    /// Sum of amount × probability of open opportunities.
    pub weighted_value: String,
    pub won_count: i64,
    pub won_value: String,
    pub lost_count: i64,
    /// Sent quotations that have not expired or been answered.
    pub quotes_awaiting: i64,
    pub quotes_awaiting_value: String,
    pub orders_count: i64,
    pub orders_value: String,
    /// Open opportunities expected to close within 14 days or overdue.
    pub closing_soon: Vec<ClosingSoon>,
}

#[utoipa::path(get, path = "/api/v1/sales/summary", tag = "sales", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 200, body = SalesSummary), (status = 403)))]
pub async fn summary(mut ctx: CompanyCtx) -> AppResult<Json<SalesSummary>> {
    let can_opp = ctx.principal.decide(&SALES_OPPORTUNITIES_VIEW);
    let can_quotes = ctx.principal.decide(&SALES_QUOTES_VIEW);
    let can_orders = ctx.principal.decide(&SALES_ORDERS_VIEW);
    let (v_opp, v_q, v_o) = (can_opp.is_allowed(), can_quotes.is_allowed(), can_orders.is_allowed());
    if !v_opp && !v_q && !v_o {
        return Err(AppError::Forbidden("you cannot see sales figures".into()));
    }
    let currency = company_currency(&mut ctx).await?;
    let today = today(&mut ctx).await?;
    let (start, end) = month_bounds(today);
    let f_opp = can_opp.scope_filter(&ctx.principal);
    let f_q = can_quotes.scope_filter(&ctx.principal);
    let f_o = can_orders.scope_filter(&ctx.principal);

    let (open_count, open_value, weighted_value, won_count, won_value, lost_count): (
        i64,
        String,
        String,
        i64,
        String,
        i64,
    ) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE status = 'open'),
                coalesce(sum(amount) FILTER (WHERE status = 'open'), 0)::numeric(16,2)::text,
                coalesce(sum(round(amount * probability / 100.0, 2)) FILTER (WHERE status = 'open'), 0)::numeric(16,2)::text,
                count(*) FILTER (WHERE status = 'won' AND closed_at >= $3 AND closed_at < $4),
                coalesce(sum(amount) FILTER (WHERE status = 'won' AND closed_at >= $3 AND closed_at < $4), 0)::numeric(16,2)::text,
                count(*) FILTER (WHERE status = 'lost' AND closed_at >= $3 AND closed_at < $4)
           FROM opportunities
          WHERE $5 AND deleted_at IS NULL AND currency = $2
            AND app_scope_permits($1, owner_user_id, branch_id, department_id)",
    )
    .bind(&f_opp)
    .bind(&currency)
    .bind(start)
    .bind(end.succ_opt().unwrap_or(end))
    .bind(v_opp)
    .fetch_one(ctx.tx.conn())
    .await?;

    let (quotes_awaiting, quotes_awaiting_value): (i64, String) = sqlx::query_as(
        "SELECT count(*), coalesce(sum(total), 0)::numeric(16,2)::text
           FROM quotations
          WHERE $4 AND deleted_at IS NULL AND status = 'sent' AND valid_until >= $3 AND currency = $2
            AND app_scope_permits($1, owner_user_id, branch_id, department_id)",
    )
    .bind(&f_q)
    .bind(&currency)
    .bind(today)
    .bind(v_q)
    .fetch_one(ctx.tx.conn())
    .await?;

    let (orders_count, orders_value): (i64, String) = sqlx::query_as(
        "SELECT count(*), coalesce(sum(total), 0)::numeric(16,2)::text
           FROM sales_orders
          WHERE $5 AND status <> 'cancelled' AND order_date BETWEEN $3 AND $4 AND currency = $2
            AND app_scope_permits($1, owner_user_id, branch_id, department_id)",
    )
    .bind(&f_o)
    .bind(&currency)
    .bind(start)
    .bind(end)
    .bind(v_o)
    .fetch_one(ctx.tx.conn())
    .await?;

    let closing_soon: Vec<ClosingSoon> = sqlx::query_as(
        "SELECT o.id, o.title, c.display_name AS customer_name, s.name AS stage_name, o.amount::text AS amount,
                o.currency::text AS currency, o.probability, o.expected_close_date
           FROM opportunities o
           JOIN pipeline_stages s ON s.id = o.stage_id
           LEFT JOIN customers c ON c.id = o.customer_id
          WHERE $3 AND o.deleted_at IS NULL AND o.status = 'open'
            AND o.expected_close_date IS NOT NULL AND o.expected_close_date <= $2 + 14
            AND app_scope_permits($1, o.owner_user_id, o.branch_id, o.department_id)
          ORDER BY o.expected_close_date, o.amount DESC
          LIMIT 6",
    )
    .bind(&f_opp)
    .bind(today)
    .bind(v_opp)
    .fetch_all(ctx.tx.conn())
    .await?;
    ctx.commit().await?;
    Ok(Json(SalesSummary {
        currency,
        period_start: start,
        period_end: end,
        can_view_opportunities: v_opp,
        can_view_quotes: v_q,
        can_view_orders: v_o,
        open_count,
        open_value,
        weighted_value,
        won_count,
        won_value,
        lost_count,
        quotes_awaiting,
        quotes_awaiting_value,
        orders_count,
        orders_value,
        closing_soon,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimals_are_normalised_and_bounded() {
        assert_eq!(clean_decimal("q", " 1,250.5 ", 9, 3).unwrap().as_deref(), Some("1250.500"));
        assert_eq!(clean_decimal("q", "007", 9, 2).unwrap().as_deref(), Some("7.00"));
        assert_eq!(clean_decimal("q", "", 9, 2).unwrap(), None);
        assert!(clean_decimal("q", "1.2345", 9, 3).is_err());
        assert!(clean_decimal("q", "-1", 9, 3).is_err());
        assert!(clean_decimal("q", "1e3", 9, 3).is_err());
        assert!(clean_decimal("q", "12345678901", 9, 2).is_err());
    }

    #[test]
    fn percentages_stay_within_range() {
        assert_eq!(clean_percent("p", Some("18")).unwrap(), "18.00");
        assert_eq!(clean_percent("p", None).unwrap(), "0.00");
        assert_eq!(clean_percent("p", Some("100")).unwrap(), "100.00");
        assert!(clean_percent("p", Some("100.01")).is_err());
        assert!(clean_percent("p", Some("250")).is_err());
        assert!(is_zero("0.00") && !is_zero("0.01"));
    }

    #[test]
    fn month_bounds_handle_december_and_leap_years() {
        let d = |y, m, d| NaiveDate::from_ymd_opt(y, m, d).unwrap();
        assert_eq!(month_bounds(d(2026, 12, 17)), (d(2026, 12, 1), d(2026, 12, 31)));
        assert_eq!(month_bounds(d(2028, 2, 3)), (d(2028, 2, 1), d(2028, 2, 29)));
    }
}
