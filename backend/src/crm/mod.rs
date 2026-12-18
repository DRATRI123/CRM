//! CRM: lead sources, leads, customers (with contacts and addresses), the
//! activity timeline and saved customer segments.
//!
//! Leads and customers carry `owner_user_id`, `branch_id` and
//! `department_id`; every list endpoint passes the caller's scope filter to
//! `app_scope_permits` so rows outside it are never read, and every
//! single-record endpoint checks the same attributes before answering.
//! A record's branch and department follow its owner's membership.

pub mod activities;
pub mod customers;
pub mod leads;
pub mod segments;
pub mod sources;

use std::collections::HashSet;

use axum::{Json, extract::Query};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::{
    auth::invalid,
    authz::{
        RecordAttrs,
        catalog::{CRM_CUSTOMERS_VIEW, CRM_LEADS_VIEW},
    },
    company::{CompanyCtx, clean_email},
    error::{AppError, AppResult},
};

pub const MAX_PAGE_SIZE: i64 = 100;

/// `page` (from 1) and `per_page` (1–100, default 25).
pub fn paging(page: Option<i64>, per_page: Option<i64>) -> (i64, i64, i64) {
    let per_page = per_page.unwrap_or(25).clamp(1, MAX_PAGE_SIZE);
    let page = page.unwrap_or(1).max(1);
    (page, per_page, (page - 1) * per_page)
}

/// Tags: trimmed, 1–40 characters, no commas, unique ignoring case, at most 20.
pub fn clean_tags(tags: &[String]) -> AppResult<Vec<String>> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for t in tags {
        let t = t.trim();
        if t.is_empty() {
            continue;
        }
        if t.chars().count() > 40 || t.contains(',') {
            return Err(invalid("tags", "each tag must be at most 40 characters, without commas"));
        }
        if seen.insert(t.to_lowercase()) {
            out.push(t.to_owned());
        }
    }
    if out.len() > 20 {
        return Err(invalid("tags", "use at most 20 tags"));
    }
    Ok(out)
}

/// Phone numbers: digits with optional `+`, spaces, `-`, `.`, `(` and `)`;
/// 6–15 digits.
pub fn clean_phone(field: &str, raw: &str) -> AppResult<Option<String>> {
    let v = raw.trim();
    if v.is_empty() {
        return Ok(None);
    }
    let digits = v.chars().filter(char::is_ascii_digit).count();
    let allowed = v.chars().all(|c| c.is_ascii_digit() || " +-.()".contains(c));
    if !allowed || !(6..=15).contains(&digits) || v.len() > 32 {
        return Err(invalid(field, "is not a valid phone number"));
    }
    Ok(Some(v.split_whitespace().collect::<Vec<_>>().join(" ")))
}

/// The last ten digits, as the database's `app_phone_key` computes them.
pub fn phone_key(phone: &str) -> Option<String> {
    let digits: String = phone.chars().filter(char::is_ascii_digit).collect();
    let start = digits.len().saturating_sub(10);
    (!digits.is_empty()).then(|| digits[start..].to_owned())
}

/// Money: up to 12 whole digits and 2 decimals, returned as `"1234.50"`.
pub fn clean_money(field: &str, raw: &str) -> AppResult<Option<String>> {
    let s = raw.trim().replace(',', "");
    if s.is_empty() {
        return Ok(None);
    }
    let (whole, frac) = s.split_once('.').unwrap_or((&s, ""));
    let ok = !whole.is_empty()
        && whole.len() <= 12
        && whole.bytes().all(|b| b.is_ascii_digit())
        && frac.len() <= 2
        && frac.bytes().all(|b| b.is_ascii_digit());
    if !ok {
        return Err(invalid(field, "must be a number with at most two decimals"));
    }
    let whole = whole.trim_start_matches('0');
    let whole = if whole.is_empty() { "0" } else { whole };
    Ok(Some(format!("{whole}.{frac:0<2}")))
}

/// `ILIKE` pattern for a free-text search, with `%`, `_` and `\\` escaped.
pub fn like_pattern(q: Option<&str>) -> Option<String> {
    let q = q?.trim();
    if q.is_empty() {
        return None;
    }
    let escaped: String = q
        .chars()
        .take(100)
        .flat_map(|c| match c {
            '%' | '_' | '\\' => vec!['\\', c],
            c => vec![c],
        })
        .collect();
    Some(format!("%{escaped}%"))
}

/// A 3-letter currency code, or the company's currency when absent.
pub async fn currency_or_default(ctx: &mut CompanyCtx, raw: Option<&str>) -> AppResult<String> {
    match raw.map(str::trim).filter(|c| !c.is_empty()) {
        Some(c) if c.len() == 3 && c.bytes().all(|b| b.is_ascii_alphabetic()) => Ok(c.to_uppercase()),
        Some(_) => Err(invalid("currency", "must be a 3-letter currency code")),
        None => Ok(sqlx::query_scalar("SELECT currency::text FROM companies WHERE id = $1")
            .bind(ctx.company_id())
            .fetch_one(ctx.tx.conn())
            .await?),
    }
}

/// An active lead source, or `422`.
pub async fn check_source(ctx: &mut CompanyCtx, id: Option<Uuid>) -> AppResult<()> {
    let Some(id) = id else { return Ok(()) };
    let ok: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM lead_sources WHERE id = $1 AND is_active)")
        .bind(id)
        .fetch_one(ctx.tx.conn())
        .await?;
    if ok { Ok(()) } else { Err(invalid("source_id", "no such active source")) }
}

/// What a lead's score is computed from.
#[derive(Debug, Clone, Default)]
pub struct ScoreSignals {
    pub has_email: bool,
    pub has_phone: bool,
    pub has_company: bool,
    pub has_value: bool,
    pub status: String,
    /// Notes, calls, meetings and emails logged (system events excluded).
    pub engagements: i64,
    pub last_activity_at: Option<DateTime<Utc>>,
}

/// Lead score, 0–100. Reachability (email 10, phone 10), firmographics
/// (company 5, estimated value 10), progress (contacted 15, qualified 30),
/// engagement (5 per logged interaction, up to 25) and recency (10 if the
/// last interaction was in the past 14 days). Unqualified and lost leads
/// score 0; converted leads keep 100.
pub fn score(s: &ScoreSignals, now: DateTime<Utc>) -> i16 {
    match s.status.as_str() {
        "unqualified" | "lost" => return 0,
        "converted" => return 100,
        _ => {}
    }
    let mut total: i64 = 0;
    total += if s.has_email { 10 } else { 0 };
    total += if s.has_phone { 10 } else { 0 };
    total += if s.has_company { 5 } else { 0 };
    total += if s.has_value { 10 } else { 0 };
    total += match s.status.as_str() {
        "contacted" => 15,
        "qualified" => 30,
        _ => 0,
    };
    total += (s.engagements.max(0) * 5).min(25);
    if s.last_activity_at.is_some_and(|t| now - t <= chrono::Duration::days(14)) {
        total += 10;
    }
    total.clamp(0, 100) as i16
}

/// Recompute and store a lead's score (does not change its version).
pub async fn rescore(ctx: &mut CompanyCtx, lead_id: Uuid) -> AppResult<i16> {
    type Row = (bool, bool, bool, bool, String, i64, Option<DateTime<Utc>>);
    let row: Option<Row> = sqlx::query_as(
        "SELECT l.email IS NOT NULL, l.phone IS NOT NULL, l.company_name IS NOT NULL,
                coalesce(l.estimated_value, 0) > 0, l.status,
                (SELECT count(*) FROM crm_activities a WHERE a.lead_id = l.id AND a.kind <> 'system'),
                (SELECT max(a.occurred_at) FROM crm_activities a WHERE a.lead_id = l.id AND a.kind <> 'system')
           FROM leads l WHERE l.id = $1",
    )
    .bind(lead_id)
    .fetch_optional(ctx.tx.conn())
    .await?;
    let Some((has_email, has_phone, has_company, has_value, status, engagements, last)) = row else {
        return Err(AppError::NotFound);
    };
    let signals =
        ScoreSignals { has_email, has_phone, has_company, has_value, status, engagements, last_activity_at: last };
    let s = score(&signals, Utc::now());
    sqlx::query("UPDATE leads SET score = $2, last_activity_at = $3 WHERE id = $1 AND (score <> $2 OR last_activity_at IS DISTINCT FROM $3)")
        .bind(lead_id)
        .bind(s)
        .bind(last)
        .execute(ctx.tx.conn())
        .await?;
    Ok(s)
}

/// Branch and department of an active member, by user id. `422` otherwise.
pub async fn owner_placement(
    ctx: &mut CompanyCtx,
    field: &str,
    user_id: Uuid,
) -> AppResult<(Option<Uuid>, Option<Uuid>)> {
    let row: Option<(Option<Uuid>, Option<Uuid>)> = sqlx::query_as(
        "SELECT branch_id, department_id FROM company_memberships
          WHERE user_id = $1 AND status = 'active' AND company_id = app_current_company()",
    )
    .bind(user_id)
    .fetch_optional(ctx.tx.conn())
    .await?;
    row.ok_or_else(|| invalid(field, "must be an active member of the company"))
}

/// The lead, customer or opportunity an activity belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Parent {
    Lead(Uuid),
    Customer(Uuid),
    Opportunity(Uuid),
}

impl Parent {
    /// `(lead_id, customer_id, opportunity_id)` with exactly one set.
    pub fn ids(self) -> (Option<Uuid>, Option<Uuid>, Option<Uuid>) {
        match self {
            Parent::Lead(id) => (Some(id), None, None),
            Parent::Customer(id) => (None, Some(id), None),
            Parent::Opportunity(id) => (None, None, Some(id)),
        }
    }
}

/// Write a system event to a record's timeline.
pub async fn log_event(ctx: &mut CompanyCtx, parent: Parent, event: &str, body: &str, data: Value) -> AppResult<()> {
    let (lead, customer, opportunity) = parent.ids();
    sqlx::query(
        "INSERT INTO crm_activities (company_id, lead_id, customer_id, opportunity_id, kind, body, event, data,
                                     author_user_id)
         VALUES ($1, $2, $3, $4, 'system', $5, $6, $7, $8)",
    )
    .bind(ctx.company_id())
    .bind(lead)
    .bind(customer)
    .bind(opportunity)
    .bind(body)
    .bind(event)
    .bind(data)
    .bind(ctx.user.user_id)
    .execute(ctx.tx.conn())
    .await?;
    Ok(())
}

/// Ownership attributes of a live lead.
pub async fn lead_attrs(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<RecordAttrs> {
    let row: Option<(Option<Uuid>, Option<Uuid>, Option<Uuid>)> = sqlx::query_as(
        "SELECT owner_user_id, branch_id, department_id FROM leads WHERE id = $1 AND deleted_at IS NULL",
    )
    .bind(id)
    .fetch_optional(ctx.tx.conn())
    .await?;
    let (owner_user_id, branch_id, department_id) = row.ok_or(AppError::NotFound)?;
    Ok(RecordAttrs { owner_user_id, branch_id, department_id })
}

/// Ownership attributes of a live customer.
pub async fn customer_attrs(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<RecordAttrs> {
    let row: Option<(Option<Uuid>, Option<Uuid>, Option<Uuid>)> = sqlx::query_as(
        "SELECT owner_user_id, branch_id, department_id FROM customers WHERE id = $1 AND deleted_at IS NULL",
    )
    .bind(id)
    .fetch_optional(ctx.tx.conn())
    .await?;
    let (owner_user_id, branch_id, department_id) = row.ok_or(AppError::NotFound)?;
    Ok(RecordAttrs { owner_user_id, branch_id, department_id })
}

/// A record that may be the same person or business.
#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct Duplicate {
    /// `lead` or `customer`.
    pub kind: String,
    pub id: Uuid,
    pub name: String,
    /// `email`, `phone` or `email,phone`.
    pub matched_on: String,
    pub owner_name: Option<String>,
    /// Whether the caller may open it.
    #[sqlx(skip)]
    pub can_open: bool,
    #[serde(skip)]
    pub owner_user_id: Option<Uuid>,
    #[serde(skip)]
    pub branch_id: Option<Uuid>,
    #[serde(skip)]
    pub department_id: Option<Uuid>,
}

/// Live leads (not converted) and customers with the same email or phone.
/// Matching sees the whole company — a duplicate is a duplicate even if
/// someone else owns it — but only names are returned, and `can_open`
/// says whether the caller may view the record.
pub async fn find_duplicates(
    ctx: &mut CompanyCtx,
    email: Option<&str>,
    phone: Option<&str>,
    exclude: Option<Uuid>,
) -> AppResult<Vec<Duplicate>> {
    let email = email.map(str::to_lowercase);
    let key = phone.and_then(phone_key);
    if email.is_none() && key.is_none() {
        return Ok(vec![]);
    }
    let mut rows: Vec<Duplicate> = sqlx::query_as(
        "WITH hits AS (
             SELECT 'lead' AS kind, l.id, l.full_name AS name,
                    concat_ws(',', CASE WHEN lower(l.email) = $1 THEN 'email' END,
                                   CASE WHEN l.phone_key = $2 THEN 'phone' END) AS matched_on,
                    l.owner_user_id, l.branch_id, l.department_id
               FROM leads l
              WHERE l.deleted_at IS NULL AND l.status <> 'converted' AND l.id IS DISTINCT FROM $3
                AND (lower(l.email) = $1 OR l.phone_key = $2)
             UNION ALL
             SELECT 'customer', c.id, c.display_name,
                    concat_ws(',', CASE WHEN lower(c.email) = $1 THEN 'email' END,
                                   CASE WHEN c.phone_key = $2 THEN 'phone' END),
                    c.owner_user_id, c.branch_id, c.department_id
               FROM customers c
              WHERE c.deleted_at IS NULL AND c.id IS DISTINCT FROM $3
                AND (lower(c.email) = $1 OR c.phone_key = $2
                     OR EXISTS (SELECT 1 FROM customer_contacts k WHERE k.customer_id = c.id
                                   AND (lower(k.email) = $1 OR app_phone_key(k.phone) = $2)))
         )
         SELECT h.kind, h.id, h.name,
                CASE WHEN h.matched_on = '' THEN 'contact' ELSE h.matched_on END AS matched_on,
                coalesce(u.display_name, u.full_name) AS owner_name,
                h.owner_user_id, h.branch_id, h.department_id
           FROM hits h LEFT JOIN users u ON u.id = h.owner_user_id
          ORDER BY h.kind DESC, h.name
          LIMIT 10",
    )
    .bind(&email)
    .bind(&key)
    .bind(exclude)
    .fetch_all(ctx.tx.conn())
    .await?;
    let leads = ctx.principal.decide(&CRM_LEADS_VIEW);
    let customers = ctx.principal.decide(&CRM_CUSTOMERS_VIEW);
    for d in &mut rows {
        let attrs =
            RecordAttrs { owner_user_id: d.owner_user_id, branch_id: d.branch_id, department_id: d.department_id };
        let decision = if d.kind == "lead" { &leads } else { &customers };
        d.can_open = decision.permits(&ctx.principal, &attrs);
    }
    Ok(rows)
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct DuplicateQuery {
    pub email: Option<String>,
    pub phone: Option<String>,
    /// A record to leave out (the one being edited).
    pub exclude: Option<Uuid>,
}

/// Possible duplicates of an email address and/or phone number.
#[utoipa::path(get, path = "/api/v1/crm/duplicates", tag = "crm", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), DuplicateQuery),
    responses((status = 200, body = Vec<Duplicate>), (status = 403)))]
pub async fn duplicates(mut ctx: CompanyCtx, Query(q): Query<DuplicateQuery>) -> AppResult<Json<Vec<Duplicate>>> {
    if !ctx.principal.decide(&crate::authz::catalog::CRM_LEADS_CREATE).is_allowed()
        && !ctx.principal.decide(&crate::authz::catalog::CRM_CUSTOMERS_CREATE).is_allowed()
        && !ctx.principal.decide(&crate::authz::catalog::CRM_LEADS_EDIT).is_allowed()
        && !ctx.principal.decide(&crate::authz::catalog::CRM_CUSTOMERS_EDIT).is_allowed()
    {
        return Err(AppError::Forbidden("missing permission to create or edit CRM records".into()));
    }
    let email = match q.email.as_deref() {
        Some(e) => clean_email("email", e).ok().flatten(),
        None => None,
    };
    let phone = q.phone.as_deref().and_then(|p| clean_phone("phone", p).ok().flatten());
    let rows = find_duplicates(&mut ctx, email.as_deref(), phone.as_deref(), q.exclude).await?;
    ctx.commit().await?;
    Ok(Json(rows))
}

/// Tags in use on leads and customers the company has, most used first.
#[utoipa::path(get, path = "/api/v1/crm/tags", tag = "crm", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 200, body = Vec<String>)))]
pub async fn tags(mut ctx: CompanyCtx) -> AppResult<Json<Vec<String>>> {
    if !ctx.principal.decide(&CRM_LEADS_VIEW).is_allowed() && !ctx.principal.decide(&CRM_CUSTOMERS_VIEW).is_allowed() {
        return Err(AppError::Forbidden("missing permission to view CRM records".into()));
    }
    let rows: Vec<String> = sqlx::query_scalar(
        "SELECT t FROM (
             SELECT unnest(tags) AS t FROM leads WHERE deleted_at IS NULL
             UNION ALL SELECT unnest(tags) FROM customers WHERE deleted_at IS NULL
         ) x GROUP BY t ORDER BY count(*) DESC, t LIMIT 200",
    )
    .fetch_all(ctx.tx.conn())
    .await?;
    ctx.commit().await?;
    Ok(Json(rows))
}

/// Headline numbers for the CRM overview, within the caller's scope.
#[derive(Debug, Serialize, ToSchema)]
pub struct CrmSummary {
    /// Open leads by status (`new`, `contacted`, `qualified`).
    pub leads_by_status: Vec<StatusCount>,
    pub open_leads: i64,
    pub open_pipeline_value: String,
    /// The company currency the pipeline value is in.
    pub currency: String,
    pub converted_last_30_days: i64,
    pub customers: i64,
    pub new_customers_last_30_days: i64,
    pub can_view_leads: bool,
    pub can_view_customers: bool,
}

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct StatusCount {
    pub status: String,
    pub count: i64,
}

#[utoipa::path(get, path = "/api/v1/crm/summary", tag = "crm", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 200, body = CrmSummary)))]
pub async fn summary(mut ctx: CompanyCtx) -> AppResult<Json<CrmSummary>> {
    let leads = ctx.principal.decide(&CRM_LEADS_VIEW);
    let customers = ctx.principal.decide(&CRM_CUSTOMERS_VIEW);
    let lf = leads.scope_filter(&ctx.principal);
    let cf = customers.scope_filter(&ctx.principal);
    let by_status: Vec<StatusCount> = sqlx::query_as(
        "SELECT status, count(*) AS count FROM leads
          WHERE deleted_at IS NULL AND app_scope_permits($1, owner_user_id, branch_id, department_id)
          GROUP BY status ORDER BY status",
    )
    .bind(&lf)
    .fetch_all(ctx.tx.conn())
    .await?;
    let (open, value, converted): (i64, String, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE status IN ('new', 'contacted', 'qualified')),
                coalesce(sum(estimated_value) FILTER (WHERE status IN ('new', 'contacted', 'qualified')), 0)::numeric(16,2)::text,
                count(*) FILTER (WHERE status = 'converted' AND converted_at > now() - interval '30 days')
           FROM leads WHERE deleted_at IS NULL AND app_scope_permits($1, owner_user_id, branch_id, department_id)",
    )
    .bind(&lf)
    .fetch_one(ctx.tx.conn())
    .await?;
    let (total, recent): (i64, i64) = sqlx::query_as(
        "SELECT count(*), count(*) FILTER (WHERE created_at > now() - interval '30 days')
           FROM customers WHERE deleted_at IS NULL AND app_scope_permits($1, owner_user_id, branch_id, department_id)",
    )
    .bind(&cf)
    .fetch_one(ctx.tx.conn())
    .await?;
    let currency = currency_or_default(&mut ctx, None).await?;
    ctx.commit().await?;
    Ok(Json(CrmSummary {
        currency,
        leads_by_status: by_status,
        open_leads: open,
        open_pipeline_value: value,
        converted_last_30_days: converted,
        customers: total,
        new_customers_last_30_days: recent,
        can_view_leads: leads.is_allowed(),
        can_view_customers: customers.is_allowed(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_trimmed_and_deduplicated() {
        let t = clean_tags(&[" VIP ".into(), "vip".into(), "".into(), "Ayurveda".into()]).unwrap();
        assert_eq!(t, vec!["VIP", "Ayurveda"]);
        assert!(clean_tags(&["a,b".into()]).is_err());
        assert!(clean_tags(&(0..21).map(|i| i.to_string()).collect::<Vec<_>>()).is_err());
    }

    #[test]
    fn phones_are_validated_and_keyed() {
        assert_eq!(clean_phone("p", " +91 98250  12345 ").unwrap().as_deref(), Some("+91 98250 12345"));
        assert!(clean_phone("p", "12345").is_err());
        assert!(clean_phone("p", "call me").is_err());
        assert_eq!(clean_phone("p", "").unwrap(), None);
        assert_eq!(phone_key("+91 98250-12345").as_deref(), Some("9825012345"));
        assert_eq!(phone_key("098250 12345").as_deref(), Some("9825012345"));
    }

    #[test]
    fn search_patterns_escape_wildcards() {
        assert_eq!(like_pattern(Some(" 50%_off ")).as_deref(), Some("%50\\%\\_off%"));
        assert_eq!(like_pattern(Some("  ")), None);
        assert_eq!(like_pattern(None), None);
    }

    #[test]
    fn money_is_normalised() {
        assert_eq!(clean_money("v", "1,25,000.5").unwrap().as_deref(), Some("125000.50"));
        assert_eq!(clean_money("v", "0").unwrap().as_deref(), Some("0.00"));
        assert_eq!(clean_money("v", " ").unwrap(), None);
        assert!(clean_money("v", "-4").is_err());
        assert!(clean_money("v", "1.234").is_err());
    }

    #[test]
    fn lead_score_rules() {
        let now = Utc::now();
        let mut s = ScoreSignals { status: "new".into(), ..Default::default() };
        assert_eq!(score(&s, now), 0);
        s.has_email = true;
        s.has_phone = true;
        s.has_company = true;
        s.has_value = true;
        assert_eq!(score(&s, now), 35);
        s.status = "qualified".into();
        s.engagements = 9;
        s.last_activity_at = Some(now - chrono::Duration::days(3));
        assert_eq!(score(&s, now), 100);
        s.last_activity_at = Some(now - chrono::Duration::days(30));
        assert_eq!(score(&s, now), 90);
        s.status = "lost".into();
        assert_eq!(score(&s, now), 0);
        s.status = "converted".into();
        assert_eq!(score(&s, now), 100);
    }
}
