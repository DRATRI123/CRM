//! Reading the active company's audit trail.

use axum::{Json, extract::Query};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::CompanyCtx;
use crate::{authz::catalog::AUDIT_LOGS_VIEW, error::AppResult};

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct AuditEntry {
    pub id: Uuid,
    pub action: String,
    pub resource_type: String,
    pub resource_id: Option<Uuid>,
    pub actor_user_id: Option<Uuid>,
    pub actor_name: Option<String>,
    /// `user`, `system` or `service`.
    pub actor_type: String,
    #[schema(value_type = Object)]
    pub changes: Value,
    pub ip_address: Option<String>,
    pub request_id: Option<String>,
    pub occurred_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct AuditQuery {
    /// 1–100, default 50.
    pub limit: Option<i64>,
    /// Return entries older than this one (keyset pagination).
    pub before: Option<Uuid>,
    /// Exact action, e.g. `company.member.removed`, or a prefix ending in `.`.
    pub action: Option<String>,
}

/// Audit entries of the active company, newest first.
#[utoipa::path(get, path = "/api/v1/audit-logs", tag = "organisation", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), AuditQuery),
    responses((status = 200, body = Vec<AuditEntry>), (status = 403)))]
pub async fn list(mut ctx: CompanyCtx, Query(q): Query<AuditQuery>) -> AppResult<Json<Vec<AuditEntry>>> {
    ctx.principal.require(&AUDIT_LOGS_VIEW)?;
    let limit = q.limit.unwrap_or(50).clamp(1, 100);
    let action = q.action.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let (exact, prefix) = match action {
        Some(a) if a.ends_with('.') => (None, Some(format!("{}%", a.replace('%', "").replace('_', "\\_")))),
        Some(a) => (Some(a.to_owned()), None),
        None => (None, None),
    };
    let rows = sqlx::query_as(
        "SELECT a.id, a.action, a.resource_type, a.resource_id, a.actor_user_id, u.full_name AS actor_name,
                a.actor_type, a.changes, host(a.ip_address) AS ip_address, a.request_id, a.occurred_at
           FROM audit_logs a LEFT JOIN users u ON u.id = a.actor_user_id
          WHERE ($1::uuid IS NULL OR (a.occurred_at, a.id) <
                    (SELECT occurred_at, id FROM audit_logs WHERE id = $1))
            AND ($2::text IS NULL OR a.action = $2)
            AND ($3::text IS NULL OR a.action LIKE $3)
          ORDER BY a.occurred_at DESC, a.id DESC
          LIMIT $4",
    )
    .bind(q.before)
    .bind(exact)
    .bind(prefix)
    .bind(limit)
    .fetch_all(ctx.tx.conn())
    .await?;
    ctx.commit().await?;
    Ok(Json(rows))
}
