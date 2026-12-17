//! Creating companies, the owner overview, and the caller's own access in
//! the active company.

use axum::{Json, extract::State, http::StatusCode};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use super::CompanyCtx;
use crate::{
    audit::{self, AuditEvent},
    auth::{AuthUser, account::valid_timezone, invalid},
    authz::{AccessDecision, Scope, catalog},
    db::{TenantContext, TenantTx},
    error::AppResult,
    http::{AppState, client::ClientMeta},
};

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateCompany {
    pub name: String,
    /// URL-safe identifier; derived from the name when omitted.
    pub slug: Option<String>,
    pub legal_name: Option<String>,
    /// IANA zone; defaults to the creator's timezone.
    pub timezone: Option<String>,
    /// ISO 4217 code; defaults to `INR`.
    pub currency: Option<String>,
    /// `en`, `gu` or `hi`; defaults to the creator's language.
    pub locale: Option<String>,
    /// Name of the headquarters branch created with the company.
    pub headquarters_name: Option<String>,
}

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct CreatedCompany {
    pub id: Uuid,
    pub name: String,
    pub slug: String,
}

/// Turn a company name into a slug candidate (`Shree Ayurveda Pvt. Ltd.` → `shree-ayurveda-pvt-ltd`).
pub fn slugify(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let mut s: String = out.trim_matches('-').chars().take(63).collect();
    while s.ends_with('-') {
        s.pop();
    }
    if s.is_empty() { "company".into() } else { s }
}

pub fn valid_slug(s: &str) -> bool {
    let b = s.as_bytes();
    (1..=64).contains(&b.len())
        && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
        && b[0] != b'-'
        && b[b.len() - 1] != b'-'
}

fn default_hq_name(locale: &str) -> &'static str {
    match locale {
        "gu" => "મુખ્ય કાર્યાલય",
        "hi" => "मुख्य कार्यालय",
        _ => "Head office",
    }
}

/// Names of the default shift and leave types, in the company's language.
fn hr_default_names(locale: &str) -> [&'static str; 4] {
    match locale {
        "gu" => ["સામાન્ય", "કેઝ્યુઅલ રજા", "માંદગી રજા", "પગાર વગરની રજા"],
        "hi" => ["सामान्य", "आकस्मिक अवकाश", "बीमारी अवकाश", "अवैतनिक अवकाश"],
        _ => ["General", "Casual leave", "Sick leave", "Unpaid leave"],
    }
}

fn crm_default_sources(locale: &str) -> [&'static str; 6] {
    match locale {
        "gu" => ["વેબસાઇટ", "ભલામણ", "રૂબરૂ મુલાકાત", "ફોન કોલ", "સોશિયલ મીડિયા", "ઝુંબેશ"],
        "hi" => ["वेबसाइट", "रेफ़रल", "सीधे आगमन", "फ़ोन कॉल", "सोशल मीडिया", "अभियान"],
        _ => ["Website", "Referral", "Walk-in", "Phone call", "Social media", "Campaign"],
    }
}

fn sales_default_pipeline(locale: &str) -> (&'static str, [&'static str; 6]) {
    match locale {
        "gu" => ("વેચાણ", ["પાત્રતા", "જરૂરિયાત વિશ્લેષણ", "પ્રસ્તાવ", "વાટાઘાટ", "જીત્યા", "ગુમાવ્યા"]),
        "hi" => ("बिक्री", ["योग्यता", "आवश्यकता विश्लेषण", "प्रस्ताव", "मोलभाव", "जीते", "हारे"]),
        _ => ("Sales", ["Qualification", "Needs analysis", "Proposal", "Negotiation", "Won", "Lost"]),
    }
}

fn is_unique_violation(e: &sqlx::Error) -> bool {
    e.as_database_error().is_some_and(|d| d.code().as_deref() == Some("23505"))
}

/// Create a company. The caller becomes its owner; a headquarters branch
/// and the system roles (Administrator, Manager, Employee) are created in
/// the same transaction.
#[utoipa::path(post, path = "/api/v1/companies", tag = "companies", security(("bearer" = [])),
    request_body = CreateCompany,
    responses((status = 201, body = CreatedCompany), (status = 409), (status = 422), (status = 429)))]
pub async fn create(
    State(state): State<AppState>,
    auth: AuthUser,
    meta: ClientMeta,
    Json(req): Json<CreateCompany>,
) -> AppResult<(StatusCode, Json<CreatedCompany>)> {
    state.limiter.hit(&format!("company:create:{}", auth.user_id), 10, std::time::Duration::from_secs(3600)).await?;

    let name = super::clean_required("name", &req.name, 200)?;
    let legal_name = match &req.legal_name {
        Some(v) => super::clean_optional("legal_name", v, 200)?,
        None => None,
    };
    let explicit_slug = match &req.slug {
        Some(s) if !s.trim().is_empty() => {
            let s = s.trim().to_lowercase();
            if !valid_slug(&s) {
                return Err(invalid("slug", "use lower-case letters, digits and single hyphens"));
            }
            Some(s)
        }
        _ => None,
    };

    let mut tx = TenantTx::begin(&state.pool, TenantContext::user_only(auth.user_id)).await?;
    let (user_locale, user_tz): (String, String) = sqlx::query_as("SELECT locale, timezone FROM users WHERE id = $1")
        .bind(auth.user_id)
        .fetch_one(tx.conn())
        .await?;
    tx.commit().await?;

    let timezone = req.timezone.as_deref().map(str::trim).unwrap_or(&user_tz).to_owned();
    if !valid_timezone(&timezone) {
        return Err(invalid("timezone", "is not a valid time zone"));
    }
    let currency = req.currency.as_deref().map(|c| c.trim().to_uppercase()).unwrap_or_else(|| "INR".into());
    if currency.len() != 3 || !currency.chars().all(|c| c.is_ascii_uppercase()) {
        return Err(invalid("currency", "must be a 3-letter ISO 4217 code"));
    }
    let locale = req.locale.as_deref().unwrap_or(&user_locale).to_owned();
    if !["en", "gu", "hi"].contains(&locale.as_str()) {
        return Err(invalid("locale", "must be en, gu or hi"));
    }
    let hq_name = match &req.headquarters_name {
        Some(v) => super::clean_optional("headquarters_name", v, 200)?,
        None => None,
    }
    .unwrap_or_else(|| default_hq_name(&locale).to_owned());

    // A derived slug that is taken gets a short random suffix; an explicit one is the caller's to change.
    let base = explicit_slug.clone().unwrap_or_else(|| slugify(&name));
    for attempt in 0..5 {
        let slug = if attempt == 0 {
            base.clone()
        } else {
            let suffix = &Uuid::now_v7().simple().to_string()[28..];
            format!("{}-{suffix}", base.chars().take(58).collect::<String>().trim_end_matches('-'))
        };
        let mut tx = TenantTx::begin(&state.pool, TenantContext::user_only(auth.user_id)).await?;
        let created: Result<Uuid, sqlx::Error> =
            sqlx::query_scalar("SELECT provision_company($1, $2, $3, $4, $5, $6, $7)")
                .bind(&name)
                .bind(&slug)
                .bind(&legal_name)
                .bind(&timezone)
                .bind(&currency)
                .bind(&locale)
                .bind(&hq_name)
                .fetch_one(tx.conn())
                .await;
        let company_id = match created {
            Ok(id) => id,
            Err(e) if is_unique_violation(&e) => {
                tx.rollback().await?;
                if explicit_slug.is_some() {
                    return Err(invalid("slug", "is already taken"));
                }
                continue;
            }
            Err(e) => return Err(e.into()),
        };
        // Enter the new company so the audit row lands in it.
        sqlx::query("SELECT set_config('app.company_id', $1, true)")
            .bind(company_id.to_string())
            .execute(tx.conn())
            .await?;
        let [shift, casual, sick, unpaid] = hr_default_names(&locale);
        sqlx::query("SELECT app_seed_hr_defaults($1, $2, $3, $4, $5)")
            .bind(company_id)
            .bind(shift)
            .bind(casual)
            .bind(sick)
            .bind(unpaid)
            .execute(tx.conn())
            .await?;
        sqlx::query("SELECT app_seed_crm_defaults($1, $2)")
            .bind(company_id)
            .bind(crm_default_sources(&locale).to_vec())
            .execute(tx.conn())
            .await?;
        let (pipeline, stages) = sales_default_pipeline(&locale);
        sqlx::query("SELECT app_seed_sales_defaults($1, $2, $3)")
            .bind(company_id)
            .bind(pipeline)
            .bind(stages.to_vec())
            .execute(tx.conn())
            .await?;
        audit::record(
            tx.conn(),
            &AuditEvent::new("company.created", "company")
                .company(company_id)
                .by_user(auth.user_id)
                .resource(company_id)
                .changes(serde_json::json!({ "name": name, "slug": slug }))
                .request(meta.request_id.clone(), meta.ip, meta.user_agent.clone()),
        )
        .await?;
        tx.commit().await?;
        return Ok((StatusCode::CREATED, Json(CreatedCompany { id: company_id, name, slug })));
    }
    Err(invalid("slug", "could not find a free slug; choose one"))
}

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct OwnedCompany {
    pub company_id: Uuid,
    pub name: String,
    pub slug: String,
    pub logo_url: Option<String>,
    pub brand_color: Option<String>,
    pub created_at: DateTime<Utc>,
    pub members: i64,
    pub branches: i64,
    pub departments: i64,
    pub pending_invitations: i64,
}

/// Headline numbers for every company the caller owns.
#[utoipa::path(get, path = "/api/v1/owner/overview", tag = "companies", security(("bearer" = [])),
    responses((status = 200, body = Vec<OwnedCompany>)))]
pub async fn owner_overview(State(state): State<AppState>, auth: AuthUser) -> AppResult<Json<Vec<OwnedCompany>>> {
    let mut tx = TenantTx::begin(&state.pool, TenantContext::user_only(auth.user_id)).await?;
    let rows = sqlx::query_as("SELECT * FROM owner_overview()").fetch_all(tx.conn()).await?;
    tx.commit().await?;
    Ok(Json(rows))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PermissionAccess {
    pub key: &'static str,
    /// Breadth of each grant, broadest first.
    pub scopes: Vec<Scope>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct MyAccess {
    pub company_id: Uuid,
    pub membership_id: Uuid,
    pub is_owner: bool,
    pub branch_id: Option<Uuid>,
    pub department_id: Option<Uuid>,
    /// Only the permissions the caller holds.
    pub permissions: Vec<PermissionAccess>,
}

/// What the caller may do in the active company (drives the UI; the API re-checks every call).
#[utoipa::path(get, path = "/api/v1/company/access", tag = "companies", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 200, body = MyAccess), (status = 403)))]
pub async fn my_access(ctx: CompanyCtx) -> AppResult<Json<MyAccess>> {
    let p = &ctx.principal;
    let permissions = catalog::ALL
        .iter()
        .filter_map(|perm| match p.decide(perm) {
            AccessDecision::Allowed(c) => {
                let mut scopes: Vec<Scope> = c.iter().map(|c| c.scope).collect();
                scopes.dedup();
                Some(PermissionAccess { key: perm.key, scopes })
            }
            AccessDecision::Denied => None,
        })
        .collect();
    let out = MyAccess {
        company_id: p.company_id,
        membership_id: p.membership_id,
        is_owner: p.is_owner,
        branch_id: p.branch_id,
        department_id: p.department_id,
        permissions,
    };
    ctx.commit().await?;
    Ok(Json(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs() {
        assert_eq!(slugify("Shree Ayurveda Pvt. Ltd."), "shree-ayurveda-pvt-ltd");
        assert_eq!(slugify("  --Ācme  & Sons-- "), "cme-sons");
        assert_eq!(slugify("શ્રી"), "company");
        assert!(slugify(&"a".repeat(100)).len() <= 63);
        assert!(valid_slug("acme-01"));
        assert!(!valid_slug("-acme") && !valid_slug("acme-") && !valid_slug("Acme") && !valid_slug(""));
    }
}
