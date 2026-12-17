//! OpenAPI 3.1 document generated from handler annotations.

use axum::Json;
use utoipa::OpenApi;

use crate::{
    authz::{Coverage, Scope, catalog},
    error::{ErrorBody, ErrorEnvelope},
};

use super::{health, meta};
use crate::auth::{account, mfa, routes as auth_routes, session};
use utoipa::{
    Modify,
    openapi::security::{HttpAuthScheme, HttpBuilder, SecurityScheme},
};

struct BearerAuth;

impl Modify for BearerAuth {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        let components = openapi.components.get_or_insert_with(Default::default);
        components.add_security_scheme(
            "bearer",
            SecurityScheme::Http(HttpBuilder::new().scheme(HttpAuthScheme::Bearer).bearer_format("JWT").build()),
        );
    }
}

#[derive(OpenApi)]
#[openapi(
    info(
        title = "CRM Platform API",
        description = "Multi-company CRM & business management platform. \
            Tenant-scoped endpoints require the `X-Company-Id` header. \
            Errors use the envelope `{\"error\":{\"code\",\"message\",\"details\",\"request_id\"}}`.",
    ),
    modifiers(&BearerAuth),
    paths(
        health::live, health::ready, meta::meta, meta::permissions,
        auth_routes::register, auth_routes::login, auth_routes::login_mfa, auth_routes::refresh,
        auth_routes::logout, auth_routes::forgot_password, auth_routes::reset_password,
        mfa::setup, mfa::confirm, mfa::disable, mfa::regenerate_recovery_codes,
        account::me, account::update_me, account::change_password, account::list_sessions,
        account::revoke_session, account::revoke_other_sessions, account::login_history,
    ),
    components(schemas(
        ErrorEnvelope, ErrorBody, health::HealthStatus, meta::Meta, meta::PermissionList,
        catalog::Permission, catalog::Action, Scope, Coverage,
        auth_routes::RegisterRequest, auth_routes::LoginRequest, auth_routes::MfaLoginRequest,
        auth_routes::LoginResponse, auth_routes::ForgotPasswordRequest, auth_routes::ResetPasswordRequest,
        session::AccessToken, mfa::TotpEnrollment, mfa::CodeRequest, mfa::RecoveryCodes, mfa::ReauthRequest,
        mfa::PasswordRequest, account::UserProfile, account::MembershipSummary, account::Me, account::UpdateProfile,
        account::ChangePassword, account::SessionInfo, account::SessionList, account::RevokedCount,
        account::LoginEvent, account::LoginEventList,
    )),
    tags(
        (name = "health", description = "Probes for orchestrators"),
        (name = "meta", description = "Service metadata"),
        (name = "auth", description = "Sign-up, sign-in, sessions, MFA, password reset"),
        (name = "account", description = "The signed-in user's own account"),
    )
)]
pub struct ApiDoc;

pub async fn spec() -> Json<utoipa::openapi::OpenApi> {
    Json(ApiDoc::openapi())
}
