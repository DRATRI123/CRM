//! CSV exports of leads and customers.
//!
//! Rows are limited to what the person may both view and export (the
//! narrower of the two scopes). Files open in Excel (UTF-8 with BOM), cells
//! that a spreadsheet would run as formulas are neutralised, the column
//! titles import straight back, and every export is audited.

use axum::{
    extract::Query,
    http::{HeaderValue, header},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::{Value, json};
use utoipa::IntoParams;

use crate::{
    analytics::csv_line,
    auth::invalid,
    authz::catalog::{CRM_CUSTOMERS_EXPORT, CRM_CUSTOMERS_VIEW, CRM_LEADS_EXPORT, CRM_LEADS_VIEW},
    company::CompanyCtx,
    crm::{leads, like_pattern},
    custom::entity::fields_of,
    error::{AppError, AppResult},
    http::client::ClientMeta,
};

pub const MAX_ROWS: i64 = 50_000;

#[derive(Debug, Deserialize, IntoParams)]
pub struct ExportQuery {
    /// Search in names, company, email and phone.
    pub q: Option<String>,
    /// Leads: `open` (default), `all` or one status. Customers: `active` (default), `all` or one status.
    pub status: Option<String>,
    pub tag: Option<String>,
}

/// A custom value as one cell.
fn text_of(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(b)) => if *b { "yes" } else { "no" }.into(),
        Some(Value::Array(a)) => a.iter().map(|x| text_of(Some(x))).collect::<Vec<_>>().join("; "),
        Some(other) => other.to_string(),
    }
}

fn attachment(body: String, name: &str) -> AppResult<Response> {
    let mut res = body.into_response();
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/csv; charset=utf-8"));
    h.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&format!("attachment; filename=\"{name}\""))
            .map_err(|e| AppError::Internal(anyhow::anyhow!(e)))?,
    );
    Ok(res)
}

type Row = (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Value,
    Value,
    String,
);

async fn export(ctx: &mut CompanyCtx, meta: &ClientMeta, entity: &str, q: &ExportQuery) -> AppResult<Response> {
    let (view, exp) = if entity == "lead" {
        (&CRM_LEADS_VIEW, &CRM_LEADS_EXPORT)
    } else {
        (&CRM_CUSTOMERS_VIEW, &CRM_CUSTOMERS_EXPORT)
    };
    ctx.principal.require(view)?;
    ctx.principal.require(exp)?;
    let view_filter = ctx.principal.decide(view).scope_filter(&ctx.principal);
    let export_filter = ctx.principal.decide(exp).scope_filter(&ctx.principal);
    let pattern = like_pattern(q.q.as_deref());
    let tag = q.tag.as_deref().map(str::trim).filter(|t| !t.is_empty());
    let status = q.status.as_deref().unwrap_or(if entity == "lead" { "open" } else { "active" }).to_owned();
    let custom = fields_of(ctx, entity).await?;

    // Columns: [title, …] then custom fields. Titles match import aliases.
    let (titles, sql): (Vec<&str>, String) = if entity == "lead" {
        if status != "open" && status != "all" && !leads::STATUSES.contains(&status.as_str()) {
            return Err(invalid("status", "unknown status"));
        }
        (
            vec!["Full name", "Company", "Job title", "Email", "Phone", "Status", "Source", "Estimated value",
                 "Currency", "Owner email", "Tags"],
            "SELECT l.full_name, l.company_name, l.title, l.email, l.phone, l.status, s.name,
                    l.estimated_value::text, l.currency, u.email::text, to_jsonb(l.tags), l.address || l.custom_data,
                    to_char(l.created_at, 'YYYY-MM-DD')
               FROM leads l LEFT JOIN lead_sources s ON s.id = l.source_id LEFT JOIN users u ON u.id = l.owner_user_id
              WHERE l.deleted_at IS NULL
                AND app_scope_permits($1, l.owner_user_id, l.branch_id, l.department_id)
                AND app_scope_permits($2, l.owner_user_id, l.branch_id, l.department_id)
                AND ($3::text IS NULL OR l.full_name ILIKE $3 OR l.company_name ILIKE $3 OR l.email ILIKE $3 OR l.phone ILIKE $3)
                AND CASE $4 WHEN 'open' THEN l.status IN ('new', 'contacted', 'qualified') WHEN 'all' THEN true ELSE l.status = $4 END
                AND ($5::text IS NULL OR EXISTS (SELECT 1 FROM unnest(l.tags) t WHERE lower(t) = lower($5)))
              ORDER BY l.created_at DESC LIMIT $6"
                .into(),
        )
    } else {
        if !["active", "inactive", "all"].contains(&status.as_str()) {
            return Err(invalid("status", "unknown status"));
        }
        (
            vec!["Name", "Type", "Legal name", "Email", "Phone", "Status", "Source", "Website", "Tax ID",
                 "Owner email", "Tags"],
            "SELECT c.display_name, c.kind, c.legal_name, c.email, c.phone, c.status, s.name, c.website, c.tax_id,
                    u.email::text, to_jsonb(c.tags), coalesce(a.address, '{}'::jsonb) || c.custom_data,
                    to_char(c.created_at, 'YYYY-MM-DD')
               FROM customers c LEFT JOIN lead_sources s ON s.id = c.source_id LEFT JOIN users u ON u.id = c.owner_user_id
               LEFT JOIN LATERAL (SELECT address FROM customer_addresses x WHERE x.customer_id = c.id
                                   ORDER BY x.is_default DESC, x.created_at LIMIT 1) a ON true
              WHERE c.deleted_at IS NULL
                AND app_scope_permits($1, c.owner_user_id, c.branch_id, c.department_id)
                AND app_scope_permits($2, c.owner_user_id, c.branch_id, c.department_id)
                AND ($3::text IS NULL OR c.display_name ILIKE $3 OR c.legal_name ILIKE $3 OR c.email ILIKE $3 OR c.phone ILIKE $3)
                AND ($4 = 'all' OR c.status = $4)
                AND ($5::text IS NULL OR EXISTS (SELECT 1 FROM unnest(c.tags) t WHERE lower(t) = lower($5)))
              ORDER BY c.created_at DESC LIMIT $6"
                .into(),
        )
    };
    let rows: Vec<Row> = sqlx::query_as(&sql)
        .bind(&view_filter)
        .bind(&export_filter)
        .bind(&pattern)
        .bind(&status)
        .bind(tag)
        .bind(MAX_ROWS)
        .fetch_all(ctx.tx.conn())
        .await?;

    // "Address" expands into its parts; custom fields follow.
    let mut header: Vec<String> = titles.iter().map(|s| (*s).to_owned()).collect();
    header.extend(
        ["Address line 1", "Address line 2", "City", "State", "Postal code", "Country", "Created"].map(String::from),
    );
    header.extend(custom.iter().map(|f| f.label.clone()));
    let mut out = String::from("\u{feff}");
    out.push_str(&csv_line(&header.iter().map(String::as_str).collect::<Vec<_>>()));
    for r in &rows {
        let tags =
            r.10.as_array()
                .map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "))
                .unwrap_or_default();
        let extra = &r.11;
        let mut cells: Vec<String> = vec![
            r.0.clone().unwrap_or_default(),
            r.1.clone().unwrap_or_default(),
            r.2.clone().unwrap_or_default(),
            r.3.clone().unwrap_or_default(),
            r.4.clone().unwrap_or_default(),
            r.5.clone().unwrap_or_default(),
            r.6.clone().unwrap_or_default(),
            r.7.clone().unwrap_or_default(),
            r.8.clone().unwrap_or_default(),
            r.9.clone().unwrap_or_default(),
            tags,
        ];
        for part in ["line1", "line2", "city", "state", "postal_code", "country"] {
            cells.push(text_of(extra.get(part)));
        }
        cells.push(r.12.clone());
        for f in &custom {
            cells.push(text_of(extra.get(&f.key)));
        }
        out.push_str(&csv_line(&cells.iter().map(String::as_str).collect::<Vec<_>>()));
    }
    let company = ctx.company_id();
    ctx.audit(
        meta,
        &format!("crm.{entity}s.exported"),
        entity,
        company,
        json!({ "rows": rows.len(), "q": q.q, "status": status, "tag": tag }),
    )
    .await?;
    let date = chrono::Utc::now().format("%Y-%m-%d");
    attachment(out, &format!("{entity}s-{date}.csv"))
}

#[utoipa::path(get, path = "/api/v1/leads/export", tag = "crm", security(("bearer" = [])),
    params(ExportQuery, ("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 200, content_type = "text/csv", body = String), (status = 403)))]
pub async fn leads_csv(mut ctx: CompanyCtx, meta: ClientMeta, Query(q): Query<ExportQuery>) -> AppResult<Response> {
    let res = export(&mut ctx, &meta, "lead", &q).await?;
    ctx.commit().await?;
    Ok(res)
}

#[utoipa::path(get, path = "/api/v1/customers/export", tag = "crm", security(("bearer" = [])),
    params(ExportQuery, ("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 200, content_type = "text/csv", body = String), (status = 403)))]
pub async fn customers_csv(mut ctx: CompanyCtx, meta: ClientMeta, Query(q): Query<ExportQuery>) -> AppResult<Response> {
    let res = export(&mut ctx, &meta, "customer", &q).await?;
    ctx.commit().await?;
    Ok(res)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_render() {
        assert_eq!(text_of(Some(&json!(["a", "b"]))), "a; b");
        assert_eq!(text_of(Some(&json!(true))), "yes");
        assert_eq!(text_of(Some(&json!(12.5))), "12.5");
        assert_eq!(text_of(None), "");
    }
}
