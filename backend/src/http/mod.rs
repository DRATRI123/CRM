//! HTTP layer: router assembly and cross-cutting middleware.

pub mod client;
pub mod health;
pub mod meta;
pub mod middleware;
pub mod openapi;

use std::{sync::Arc, time::Duration};

use axum::{
    Router,
    http::{HeaderName, HeaderValue, Method, StatusCode, header},
    routing::{delete, get, post},
};
use sqlx::PgPool;
use tower_http::{
    cors::{AllowOrigin, CorsLayer},
    limit::RequestBodyLimitLayer,
    sensitive_headers::SetSensitiveRequestHeadersLayer,
    timeout::TimeoutLayer,
};

use crate::{auth, config::Config, error::AppError, mail::Mailer, rate_limit::RateLimiter};

/// Shared state handed to every handler.
#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub config: Arc<Config>,
    pub limiter: Arc<RateLimiter>,
    pub mailer: Arc<Mailer>,
}

impl AppState {
    /// Build state from configuration (connects to Redis / SMTP when configured).
    pub async fn from_config(pool: PgPool, config: Config) -> anyhow::Result<Self> {
        let limiter = RateLimiter::connect(config.redis_url.as_deref()).await?;
        let mailer = Mailer::from_config(config.smtp_url.as_deref(), &config.mail_from)?;
        Ok(Self { pool, config: Arc::new(config), limiter: Arc::new(limiter), mailer: Arc::new(mailer) })
    }
}

pub fn router(state: AppState) -> Router {
    let cors = cors_layer(&state.config);
    let api_v1 = Router::new()
        .route("/meta", get(meta::meta))
        .route("/permissions", get(meta::permissions))
        .route("/auth/register", post(auth::routes::register))
        .route("/auth/login", post(auth::routes::login))
        .route("/auth/login/mfa", post(auth::routes::login_mfa))
        .route("/auth/refresh", post(auth::routes::refresh))
        .route("/auth/logout", post(auth::routes::logout))
        .route("/auth/password/forgot", post(auth::routes::forgot_password))
        .route("/auth/password/reset", post(auth::routes::reset_password))
        .route("/auth/mfa/totp/setup", post(auth::mfa::setup))
        .route("/auth/mfa/totp/confirm", post(auth::mfa::confirm))
        .route("/auth/mfa/totp/disable", post(auth::mfa::disable))
        .route("/auth/mfa/recovery-codes", post(auth::mfa::regenerate_recovery_codes))
        .route("/me", get(auth::account::me).patch(auth::account::update_me))
        .route("/me/password", post(auth::account::change_password))
        .route("/me/sessions", get(auth::account::list_sessions))
        .route("/me/sessions/revoke-others", post(auth::account::revoke_other_sessions))
        .route("/me/sessions/{id}", delete(auth::account::revoke_session))
        .route("/me/login-history", get(auth::account::login_history));

    Router::new()
        .route("/health/live", get(health::live))
        .route("/health/ready", get(health::ready))
        .route("/api/openapi.json", get(openapi::spec))
        .nest("/api/v1", api_v1)
        .fallback(|| async { AppError::NotFound })
        // Router::layer wraps one at a time; the last added runs first (outermost).
        .layer(RequestBodyLimitLayer::new(state.config.max_body_bytes))
        .layer(TimeoutLayer::with_status_code(
            StatusCode::REQUEST_TIMEOUT,
            Duration::from_secs(state.config.request_timeout_secs),
        ))
        .layer(cors)
        .layer(axum::middleware::from_fn(middleware::security_headers))
        .layer(axum::middleware::from_fn(middleware::request_context))
        .layer(SetSensitiveRequestHeadersLayer::new([header::AUTHORIZATION, header::COOKIE]))
        .with_state(state)
}

fn cors_layer(config: &Config) -> CorsLayer {
    let origins: Vec<HeaderValue> =
        config.cors_allowed_origins.iter().filter_map(|o| HeaderValue::from_str(o).ok()).collect();
    CorsLayer::new()
        .allow_origin(AllowOrigin::list(origins))
        .allow_credentials(true)
        .allow_methods([Method::GET, Method::POST, Method::PUT, Method::PATCH, Method::DELETE])
        .allow_headers([
            header::AUTHORIZATION,
            header::CONTENT_TYPE,
            header::IF_MATCH,
            HeaderName::from_static("x-company-id"),
            HeaderName::from_static("x-request-id"),
            HeaderName::from_static("idempotency-key"),
            HeaderName::from_static(auth::CSRF_HEADER),
        ])
        .expose_headers([HeaderName::from_static("x-request-id"), header::ETAG])
        .max_age(Duration::from_secs(600))
}
