//! Multi-company administration: provisioning, the active-company context,
//! company profile, branches, departments, members, roles, invitations,
//! the owner overview and the audit log.
//!
//! Every handler that touches company data takes a [`CompanyCtx`]: the
//! caller's identity, the company named by the `X-Company-Id` header, a
//! tenant-scoped transaction for that company (so RLS applies), and the
//! caller's [`Principal`] in it. A user with no active membership in the
//! company gets `403` before any handler code runs.

pub mod audit_log;
pub mod branches;
pub mod departments;
pub mod invitations;
pub mod members;
pub mod profile;
pub mod provision;
pub mod roles;

use axum::{extract::FromRequestParts, http::request::Parts};
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    audit::{self, AuditEvent},
    auth::{ApiKeyGrant, AuthUser, CompanyScoped},
    authz::{Principal, load_principal},
    db::{TenantContext, TenantTx},
    error::AppError,
    http::{AppState, client::ClientMeta},
};

pub const COMPANY_HEADER: &str = "x-company-id";

/// The caller acting inside one company.
pub struct CompanyCtx {
    pub user: AuthUser,
    pub principal: Principal,
    pub tx: TenantTx,
    /// The API key the request was made with, if any.
    pub api_key: Option<Uuid>,
}

impl FromRequestParts<AppState> for CompanyCtx {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        parts.extensions.insert(CompanyScoped);
        let user = AuthUser::from_request_parts(parts, state).await?;
        let grant = parts.extensions.get::<ApiKeyGrant>().copied();
        let named = match parts.headers.get(COMPANY_HEADER) {
            Some(v) => Some(
                v.to_str()
                    .ok()
                    .and_then(|s| Uuid::parse_str(s.trim()).ok())
                    .ok_or_else(|| AppError::BadRequest("the X-Company-Id header must name a company".into()))?,
            ),
            None => None,
        };
        // An API key is bound to one company; the header is then optional.
        let company_id = match (named, grant) {
            (Some(c), Some(g)) if c != g.company_id => {
                return Err(AppError::Forbidden("this API key belongs to another company".into()));
            }
            (Some(c), _) => c,
            (None, Some(g)) => g.company_id,
            (None, None) => {
                return Err(AppError::BadRequest("the X-Company-Id header must name a company".into()));
            }
        };
        let mut tx = TenantTx::begin(&state.pool, TenantContext::new(user.user_id, company_id)).await?;
        let principal = load_principal(tx.conn(), user.user_id, company_id).await?;
        Ok(Self { user, principal, tx, api_key: grant.map(|g| g.key_id) })
    }
}

impl CompanyCtx {
    pub fn company_id(&self) -> Uuid {
        self.principal.company_id
    }

    /// Refuse requests made with an API key: managing keys, webhooks and
    /// providers, and the assistant, need a signed-in person.
    pub fn require_signed_in(&self) -> Result<(), AppError> {
        match self.api_key {
            Some(_) => Err(AppError::Forbidden("this needs a signed-in person; API keys cannot do it".into())),
            None => Ok(()),
        }
    }

    /// Record an audit event for this company, in this transaction.
    pub async fn audit(
        &mut self,
        meta: &ClientMeta,
        action: &str,
        resource_type: &str,
        resource_id: Uuid,
        changes: Value,
    ) -> Result<(), AppError> {
        let event = AuditEvent::new(action, resource_type)
            .company(self.principal.company_id)
            .by_user(self.user.user_id)
            .resource(resource_id)
            .changes(match (self.api_key, changes) {
                (Some(k), Value::Object(mut m)) => {
                    m.insert("via_api_key".into(), json!(k));
                    Value::Object(m)
                }
                (_, c) => c,
            })
            .request(meta.request_id.clone(), meta.ip, meta.user_agent.clone());
        audit::record(self.tx.conn(), &event).await?;
        Ok(())
    }

    pub async fn commit(self) -> Result<(), AppError> {
        self.tx.commit().await?;
        Ok(())
    }
}

/// For PATCH bodies: distinguishes an absent field (`None`) from an
/// explicit `null` (`Some(None)`), which clears the value.
pub fn nullable<'de, D, T>(d: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(d).map(Some)
}

/// `409` for an optimistic-concurrency miss.
pub fn stale() -> AppError {
    AppError::Conflict("this record was changed by someone else; reload and try again".into())
}

/// `{"field": {"from": a, "to": b}}` entry for audit diffs, only when changed.
pub fn diff(changes: &mut serde_json::Map<String, Value>, field: &str, from: Value, to: Value) {
    if from != to {
        changes.insert(field.to_owned(), json!({ "from": from, "to": to }));
    }
}

/// Trim; `""` becomes `None`. Rejects values longer than `max` characters.
pub fn clean_optional(field: &str, value: &str, max: usize) -> Result<Option<String>, AppError> {
    let v = value.trim();
    if v.chars().count() > max {
        return Err(crate::auth::invalid(field, &format!("must be at most {max} characters")));
    }
    Ok((!v.is_empty()).then(|| v.to_owned()))
}

/// Trim and require 1..=max characters.
pub fn clean_required(field: &str, value: &str, max: usize) -> Result<String, AppError> {
    clean_optional(field, value, max)?.ok_or_else(|| crate::auth::invalid(field, "is required"))
}

/// Branch / department codes: upper-case letters, digits, `_` and `-`.
pub fn clean_code(field: &str, value: &str) -> Result<String, AppError> {
    let v = value.trim().to_uppercase();
    if v.is_empty() || v.len() > 32 || !v.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return Err(crate::auth::invalid(field, "use 1–32 letters, digits, '-' or '_'"));
    }
    Ok(v)
}

/// Optional email with a light sanity check.
pub fn clean_email(field: &str, value: &str) -> Result<Option<String>, AppError> {
    let Some(v) = clean_optional(field, value, 254)? else { return Ok(None) };
    crate::auth::normalize_email(&v).map(Some).map_err(|_| crate::auth::invalid(field, "is not a valid email address"))
}

/// Postal address object: known string fields only, each ≤ 200 characters.
pub fn clean_address(value: &Value) -> Result<Value, AppError> {
    const FIELDS: [&str; 6] = ["line1", "line2", "city", "state", "postal_code", "country"];
    let Value::Object(map) = value else { return Err(crate::auth::invalid("address", "must be an object")) };
    let mut out = serde_json::Map::new();
    for (k, v) in map {
        if !FIELDS.contains(&k.as_str()) {
            return Err(crate::auth::invalid("address", &format!("unknown field `{k}`")));
        }
        let Value::String(s) = v else {
            return Err(crate::auth::invalid("address", &format!("`{k}` must be text")));
        };
        if let Some(s) = clean_optional("address", s, 200)? {
            out.insert(k.clone(), Value::String(s));
        }
    }
    Ok(Value::Object(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_normalised() {
        assert_eq!(clean_code("code", " ahm-01 ").unwrap(), "AHM-01");
        assert!(clean_code("code", "").is_err());
        assert!(clean_code("code", "has space").is_err());
        assert!(clean_code("code", &"X".repeat(33)).is_err());
    }

    #[test]
    fn address_accepts_known_fields_only() {
        let ok = clean_address(&json!({"city": " Surat ", "line2": ""})).unwrap();
        assert_eq!(ok, json!({"city": "Surat"}));
        assert!(clean_address(&json!({"planet": "Mars"})).is_err());
        assert!(clean_address(&json!({"city": 5})).is_err());
        assert!(clean_address(&json!("Surat")).is_err());
    }

    #[test]
    fn optional_strings() {
        assert_eq!(clean_optional("f", "  ", 5).unwrap(), None);
        assert_eq!(clean_optional("f", " ab ", 5).unwrap().as_deref(), Some("ab"));
        assert!(clean_optional("f", "abcdef", 5).is_err());
        assert!(clean_required("f", " ", 5).is_err());
    }
}
