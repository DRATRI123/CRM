//! Public, non-tenant metadata endpoints.

use axum::Json;
use serde::Serialize;
use utoipa::ToSchema;

use crate::authz::catalog::{self, Permission};

#[derive(Debug, Serialize, ToSchema)]
pub struct Meta {
    #[schema(example = "crm-api")]
    pub name: &'static str,
    #[schema(example = "0.1.0")]
    pub version: &'static str,
    #[schema(example = "v1")]
    pub api_version: &'static str,
    /// Locales the platform ships translations for.
    pub locales: &'static [&'static str],
}

/// Service identity and capabilities.
#[utoipa::path(get, path = "/api/v1/meta", tag = "meta", responses((status = 200, body = Meta)))]
pub async fn meta() -> Json<Meta> {
    Json(Meta { name: "crm-api", version: env!("CARGO_PKG_VERSION"), api_version: "v1", locales: &["en", "gu", "hi"] })
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PermissionList {
    pub data: Vec<Permission>,
}

/// The catalog of permission keys roles can be granted (used by the role editor).
#[utoipa::path(get, path = "/api/v1/permissions", tag = "meta", responses((status = 200, body = PermissionList)))]
pub async fn permissions() -> Json<PermissionList> {
    Json(PermissionList { data: catalog::ALL.to_vec() })
}
