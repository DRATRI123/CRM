//! The active company's profile, branding and regional settings.

use axum::Json;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use utoipa::ToSchema;
use uuid::Uuid;

use super::{CompanyCtx, clean_address, clean_email, clean_optional, clean_required, diff, stale};
use crate::{
    auth::{account::valid_timezone, invalid},
    authz::catalog::{COMPANY_PROFILE_EDIT, COMPANY_PROFILE_VIEW},
    error::AppResult,
    http::client::ClientMeta,
};

#[derive(Debug, Clone, Serialize, ToSchema, sqlx::FromRow)]
pub struct CompanyProfile {
    pub id: Uuid,
    pub name: String,
    pub legal_name: Option<String>,
    pub slug: String,
    pub registration_number: Option<String>,
    /// e.g. GSTIN.
    pub tax_id: Option<String>,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub website: Option<String>,
    pub logo_url: Option<String>,
    pub brand_color: Option<String>,
    pub timezone: String,
    pub currency: String,
    pub locale: String,
    #[schema(value_type = Object)]
    pub address: Value,
    /// Days audit entries are kept (365–3650).
    pub audit_retention_days: i32,
    pub status: String,
    pub created_at: DateTime<Utc>,
    pub version: i32,
}

const SELECT: &str = "SELECT id, name, legal_name, slug, registration_number, tax_id, email, phone, website,
        logo_url, brand_color, timezone, currency::text AS currency, locale, address, audit_retention_days, status, created_at, version
   FROM companies WHERE id = $1";

/// The active company's profile.
#[utoipa::path(get, path = "/api/v1/company", tag = "companies", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 200, body = CompanyProfile), (status = 403)))]
pub async fn get(mut ctx: CompanyCtx) -> AppResult<Json<CompanyProfile>> {
    ctx.principal.require(&COMPANY_PROFILE_VIEW)?;
    let id = ctx.company_id();
    let profile = sqlx::query_as(SELECT).bind(id).fetch_one(ctx.tx.conn()).await?;
    ctx.commit().await?;
    Ok(Json(profile))
}

/// Text fields accept `""` to clear them.
#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateCompany {
    /// Must match the current version (optimistic concurrency).
    pub version: i32,
    pub name: Option<String>,
    pub legal_name: Option<String>,
    pub registration_number: Option<String>,
    pub tax_id: Option<String>,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub website: Option<String>,
    pub logo_url: Option<String>,
    /// `#RRGGBB`.
    pub brand_color: Option<String>,
    pub timezone: Option<String>,
    pub currency: Option<String>,
    pub locale: Option<String>,
    #[schema(value_type = Option<Object>)]
    pub address: Option<Value>,
    /// Days audit entries are kept, 365–3650.
    pub audit_retention_days: Option<i32>,
}

fn clean_url(field: &str, v: &str) -> AppResult<Option<String>> {
    let Some(v) = clean_optional(field, v, 500)? else { return Ok(None) };
    if !(v.starts_with("https://") || v.starts_with("http://")) || v.contains(char::is_whitespace) {
        return Err(invalid(field, "must be an http(s) URL"));
    }
    Ok(Some(v))
}

/// Edit the active company's profile.
#[utoipa::path(patch, path = "/api/v1/company", tag = "companies", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    request_body = UpdateCompany,
    responses((status = 200, body = CompanyProfile), (status = 403), (status = 409), (status = 422)))]
pub async fn update(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Json(req): Json<UpdateCompany>,
) -> AppResult<Json<CompanyProfile>> {
    ctx.principal.require(&COMPANY_PROFILE_EDIT)?;
    let id = ctx.company_id();
    let cur: CompanyProfile = sqlx::query_as(SELECT).bind(id).fetch_one(ctx.tx.conn()).await?;
    if cur.version != req.version {
        return Err(stale());
    }
    let mut next = cur.clone();
    let opt = |f: &str, v: &Option<String>, cur: &Option<String>, max| -> AppResult<Option<String>> {
        match v {
            Some(v) => clean_optional(f, v, max),
            None => Ok(cur.clone()),
        }
    };
    if let Some(v) = &req.name {
        next.name = clean_required("name", v, 200)?;
    }
    next.legal_name = opt("legal_name", &req.legal_name, &cur.legal_name, 200)?;
    next.registration_number = opt("registration_number", &req.registration_number, &cur.registration_number, 64)?;
    next.tax_id = opt("tax_id", &req.tax_id, &cur.tax_id, 64)?.map(|s| s.to_uppercase());
    next.phone = opt("phone", &req.phone, &cur.phone, 40)?;
    if let Some(v) = &req.email {
        next.email = clean_email("email", v)?;
    }
    if let Some(v) = &req.website {
        next.website = clean_url("website", v)?;
    }
    if let Some(v) = &req.logo_url {
        next.logo_url = clean_url("logo_url", v)?;
    }
    if let Some(v) = &req.brand_color {
        next.brand_color = clean_optional("brand_color", v, 7)?;
        if let Some(c) = &next.brand_color
            && !(c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|c| c.is_ascii_hexdigit()))
        {
            return Err(invalid("brand_color", "must look like #0F6E5F"));
        }
    }
    if let Some(v) = &req.timezone {
        let v = v.trim();
        if !valid_timezone(v) {
            return Err(invalid("timezone", "is not a valid time zone"));
        }
        next.timezone = v.to_owned();
    }
    if let Some(v) = &req.currency {
        let v = v.trim().to_uppercase();
        if v.len() != 3 || !v.chars().all(|c| c.is_ascii_uppercase()) {
            return Err(invalid("currency", "must be a 3-letter ISO 4217 code"));
        }
        next.currency = v;
    }
    if let Some(v) = &req.locale {
        if !["en", "gu", "hi"].contains(&v.as_str()) {
            return Err(invalid("locale", "must be en, gu or hi"));
        }
        next.locale = v.clone();
    }
    if let Some(v) = &req.address {
        next.address = clean_address(v)?;
    }
    if let Some(v) = req.audit_retention_days {
        if !(365..=3650).contains(&v) {
            return Err(invalid("audit_retention_days", "must be between 365 and 3650 days"));
        }
        next.audit_retention_days = v;
    }

    let updated = sqlx::query(
        "UPDATE companies SET name = $2, legal_name = $3, registration_number = $4, tax_id = $5, email = $6,
                phone = $7, website = $8, logo_url = $9, brand_color = $10, timezone = $11, currency = $12,
                locale = $13, address = $14, audit_retention_days = $16
          WHERE id = $1 AND version = $15",
    )
    .bind(id)
    .bind(&next.name)
    .bind(&next.legal_name)
    .bind(&next.registration_number)
    .bind(&next.tax_id)
    .bind(&next.email)
    .bind(&next.phone)
    .bind(&next.website)
    .bind(&next.logo_url)
    .bind(&next.brand_color)
    .bind(&next.timezone)
    .bind(&next.currency)
    .bind(&next.locale)
    .bind(&next.address)
    .bind(req.version)
    .bind(next.audit_retention_days)
    .execute(ctx.tx.conn())
    .await?;
    if updated.rows_affected() == 0 {
        return Err(stale());
    }

    let mut changes = Map::new();
    diff(&mut changes, "name", json!(cur.name), json!(next.name));
    diff(&mut changes, "legal_name", json!(cur.legal_name), json!(next.legal_name));
    diff(&mut changes, "registration_number", json!(cur.registration_number), json!(next.registration_number));
    diff(&mut changes, "tax_id", json!(cur.tax_id), json!(next.tax_id));
    diff(&mut changes, "email", json!(cur.email), json!(next.email));
    diff(&mut changes, "phone", json!(cur.phone), json!(next.phone));
    diff(&mut changes, "website", json!(cur.website), json!(next.website));
    diff(&mut changes, "logo_url", json!(cur.logo_url), json!(next.logo_url));
    diff(&mut changes, "brand_color", json!(cur.brand_color), json!(next.brand_color));
    diff(&mut changes, "timezone", json!(cur.timezone), json!(next.timezone));
    diff(&mut changes, "currency", json!(cur.currency), json!(next.currency));
    diff(&mut changes, "locale", json!(cur.locale), json!(next.locale));
    diff(&mut changes, "address", cur.address.clone(), next.address.clone());
    diff(&mut changes, "audit_retention_days", json!(cur.audit_retention_days), json!(next.audit_retention_days));
    if !changes.is_empty() {
        ctx.audit(&meta, "company.profile.updated", "company", id, Value::Object(changes)).await?;
    }
    let profile = sqlx::query_as(SELECT).bind(id).fetch_one(ctx.tx.conn()).await?;
    ctx.commit().await?;
    Ok(Json(profile))
}
