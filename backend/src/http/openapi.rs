//! OpenAPI 3.1 document generated from handler annotations.

use axum::Json;
use utoipa::OpenApi;

use crate::{
    authz::{Coverage, Scope, catalog},
    error::{ErrorBody, ErrorEnvelope},
};

use super::{health, meta};

#[derive(OpenApi)]
#[openapi(
    info(
        title = "CRM Platform API",
        description = "Multi-company CRM & business management platform. \
            Tenant-scoped endpoints require the `X-Company-Id` header. \
            Errors use the envelope `{\"error\":{\"code\",\"message\",\"details\",\"request_id\"}}`.",
    ),
    paths(health::live, health::ready, meta::meta, meta::permissions),
    components(schemas(
        ErrorEnvelope, ErrorBody, health::HealthStatus, meta::Meta, meta::PermissionList,
        catalog::Permission, catalog::Action, Scope, Coverage,
    )),
    tags(
        (name = "health", description = "Probes for orchestrators"),
        (name = "meta", description = "Service metadata"),
    )
)]
pub struct ApiDoc;

pub async fn spec() -> Json<utoipa::openapi::OpenApi> {
    Json(ApiDoc::openapi())
}
