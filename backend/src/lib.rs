//! CRM platform core API — a modular monolith.
//!
//! Module map (see docs/ARCHITECTURE.md):
//! * [`config`]    typed environment configuration
//! * [`db`]        pools, migrations and tenant-scoped (RLS) transactions
//! * [`auth`]      identity, sessions, MFA, password reset
//! * [`company`]   companies, branches, departments, members, invitations
//! * [`authz`]     permission catalog and RBAC/ABAC evaluation
//! * [`audit`]     append-only audit trail
//! * [`http`]      router, middleware, OpenAPI
//! * [`internal_auth`] HMAC signing for calls to the Python service
//! * [`error`]     error type and JSON envelope

pub mod analytics;
pub mod assistant;
pub mod audit;
pub mod auth;
pub mod authz;
pub mod automation;
pub mod company;
pub mod config;
pub mod crm;
pub mod crypto;
pub mod custom;
pub mod db;
pub mod documents;
pub mod error;
pub mod hr;
pub mod http;
pub mod integrations;
pub mod internal_auth;
pub mod mail;
pub mod notify;
pub mod ops;
pub mod rate_limit;
pub mod sales;
pub mod server_settings;
pub mod storage;
pub mod telemetry;
pub mod work;

pub use http::{AppState, router};
