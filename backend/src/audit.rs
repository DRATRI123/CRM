//! Append-only audit trail.
//!
//! Audit events are written in the **same transaction** as the change they
//! describe, so a change can never be committed without its audit record.

use serde_json::Value;
use sqlx::PgConnection;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActorType {
    User,
    System,
    Service,
}

impl ActorType {
    fn as_str(self) -> &'static str {
        match self {
            ActorType::User => "user",
            ActorType::System => "system",
            ActorType::Service => "service",
        }
    }
}

#[derive(Debug, Clone)]
pub struct AuditEvent {
    pub company_id: Option<Uuid>,
    pub actor_user_id: Option<Uuid>,
    pub actor_type: ActorType,
    /// Dotted verb, e.g. `company.branch.created`.
    pub action: String,
    pub resource_type: String,
    pub resource_id: Option<Uuid>,
    /// `{"field": {"from": …, "to": …}}` — never include secrets.
    pub changes: Value,
    pub ip_address: Option<std::net::IpAddr>,
    pub user_agent: Option<String>,
    pub request_id: Option<String>,
}

impl AuditEvent {
    pub fn new(action: impl Into<String>, resource_type: impl Into<String>) -> Self {
        Self {
            company_id: None,
            actor_user_id: None,
            actor_type: ActorType::System,
            action: action.into(),
            resource_type: resource_type.into(),
            resource_id: None,
            changes: Value::Object(Default::default()),
            ip_address: None,
            user_agent: None,
            request_id: None,
        }
    }

    pub fn company(mut self, id: Uuid) -> Self {
        self.company_id = Some(id);
        self
    }

    pub fn by_user(mut self, id: Uuid) -> Self {
        self.actor_user_id = Some(id);
        self.actor_type = ActorType::User;
        self
    }

    pub fn resource(mut self, id: Uuid) -> Self {
        self.resource_id = Some(id);
        self
    }

    pub fn changes(mut self, changes: Value) -> Self {
        self.changes = changes;
        self
    }

    pub fn request(mut self, request_id: Option<String>, ip: Option<std::net::IpAddr>, ua: Option<String>) -> Self {
        self.request_id = request_id;
        self.ip_address = ip;
        self.user_agent = ua.map(|s| s.chars().take(512).collect());
        self
    }
}

/// Write an audit event on `conn` (normally a [`crate::db::TenantTx`] connection).
pub async fn record(conn: &mut PgConnection, e: &AuditEvent) -> Result<Uuid, sqlx::Error> {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO audit_logs
            (id, company_id, actor_user_id, actor_type, action, resource_type, resource_id,
             changes, ip_address, user_agent, request_id)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9::inet, $10, $11)",
    )
    .bind(id)
    .bind(e.company_id)
    .bind(e.actor_user_id)
    .bind(e.actor_type.as_str())
    .bind(&e.action)
    .bind(&e.resource_type)
    .bind(e.resource_id)
    .bind(&e.changes)
    .bind(e.ip_address.map(|ip| ip.to_string()))
    .bind(&e.user_agent)
    .bind(&e.request_id)
    .execute(conn)
    .await?;
    Ok(id)
}
