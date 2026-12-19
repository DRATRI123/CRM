//! HTTP layer: router assembly and cross-cutting middleware.

pub mod client;
pub mod health;
pub mod idempotency;
pub mod meta;
pub mod metrics;
pub mod middleware;
pub mod openapi;

use std::{sync::Arc, time::Duration};

use axum::{
    Router,
    extract::State,
    http::{HeaderName, HeaderValue, Method, StatusCode, header},
    routing::{any, delete, get, patch, post, put},
};
use sqlx::PgPool;
use tower_http::{
    cors::{AllowOrigin, CorsLayer},
    limit::RequestBodyLimitLayer,
    sensitive_headers::SetSensitiveRequestHeadersLayer,
    timeout::TimeoutLayer,
};

use crate::{
    analytics, assistant, auth, automation, company, config::Config, crm, custom, documents, error::AppError, hr,
    integrations, mail::Mailer, notify, rate_limit::RateLimiter, sales, storage::Storage, work,
};

/// Shared state handed to every handler.
#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub config: Arc<Config>,
    pub limiter: Arc<RateLimiter>,
    pub mailer: Arc<Mailer>,
    pub storage: Arc<Storage>,
    /// Email, Google and AI settings saved in the app (see `server_settings`).
    pub server: Arc<crate::server_settings::ServerSettings>,
}

impl AppState {
    /// Build state from configuration (connects to Redis / SMTP when configured).
    pub async fn from_config(pool: PgPool, config: Config) -> anyhow::Result<Self> {
        let limiter = RateLimiter::connect(config.redis_url.as_deref()).await?;
        let mailer = Mailer::switchable(Mailer::from_config(config.smtp_url.as_deref(), &config.mail_from)?);
        let storage = Storage::from_config(&config.storage)?;
        Ok(Self {
            pool,
            config: Arc::new(config),
            limiter: Arc::new(limiter),
            mailer: Arc::new(mailer),
            storage: Arc::new(storage),
            server: Arc::default(),
        })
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
        .route("/auth/providers", get(auth::google::providers))
        .route("/server/settings", get(crate::server_settings::get_settings))
        .route("/server/settings/email/test", post(crate::server_settings::test_email))
        .route(
            "/server/settings/{section}",
            axum::routing::put(crate::server_settings::put_section).delete(crate::server_settings::delete_section),
        )
        .route("/auth/google/start", get(auth::google::start))
        .route("/auth/google/callback", get(auth::google::callback))
        .route("/auth/mfa/totp/setup", post(auth::mfa::setup))
        .route("/auth/mfa/totp/confirm", post(auth::mfa::confirm))
        .route("/auth/mfa/totp/disable", post(auth::mfa::disable))
        .route("/auth/mfa/recovery-codes", post(auth::mfa::regenerate_recovery_codes))
        .route("/me", get(auth::account::me).patch(auth::account::update_me))
        .route("/me/password", post(auth::account::change_password))
        .route("/me/sessions", get(auth::account::list_sessions))
        .route("/me/sessions/revoke-others", post(auth::account::revoke_other_sessions))
        .route("/me/sessions/{id}", delete(auth::account::revoke_session))
        .route("/me/login-history", get(auth::account::login_history))
        .route("/companies", post(company::provision::create))
        .route("/owner/overview", get(company::provision::owner_overview))
        .route("/company", get(company::profile::get).patch(company::profile::update))
        .route("/company/access", get(company::provision::my_access))
        .route("/branches", get(company::branches::list).post(company::branches::create))
        .route("/branches/{id}", patch(company::branches::update).delete(company::branches::delete))
        .route("/departments", get(company::departments::list).post(company::departments::create))
        .route("/departments/{id}", patch(company::departments::update).delete(company::departments::delete))
        .route("/members", get(company::members::list))
        .route("/members/{id}", patch(company::members::update).delete(company::members::remove))
        .route("/members/{id}/roles", put(company::members::set_roles))
        .route("/roles", get(company::roles::list).post(company::roles::create))
        .route("/roles/{id}", get(company::roles::get).patch(company::roles::update).delete(company::roles::delete))
        .route("/employees/{id}", get(hr::profiles::get).patch(hr::profiles::update))
        .route("/employees/{id}/compensation", get(hr::compensation::list).post(hr::compensation::create))
        .route("/shifts", get(hr::shifts::list).post(hr::shifts::create))
        .route("/shifts/{id}", patch(hr::shifts::update).delete(hr::shifts::delete))
        .route("/holidays", get(hr::holidays::list).post(hr::holidays::create))
        .route("/holidays/{id}", delete(hr::holidays::delete))
        .route("/attendance", get(hr::attendance::list).put(hr::attendance::correct))
        .route("/attendance/today", get(hr::attendance::today))
        .route("/attendance/summary", get(hr::attendance::summary))
        .route("/attendance/check-in", post(hr::attendance::check_in))
        .route("/attendance/check-out", post(hr::attendance::check_out))
        .route("/leave-types", get(hr::leave::list_types).post(hr::leave::create_type))
        .route("/leave-types/{id}", patch(hr::leave::update_type))
        .route("/leave/balances", get(hr::leave::balances))
        .route("/leave-requests", get(hr::leave::list_requests).post(hr::leave::create_request))
        .route("/leave-requests/{id}/decision", post(hr::leave::decide))
        .route("/leave-requests/{id}/cancel", post(hr::leave::cancel))
        .route("/invitations", get(company::invitations::list).post(company::invitations::create))
        .route("/invitations/preview", get(company::invitations::preview))
        .route("/invitations/accept", post(company::invitations::accept))
        .route("/invitations/{id}", delete(company::invitations::revoke))
        .route("/audit-logs", get(company::audit_log::list))
        .route("/lead-sources", get(crm::sources::list).post(crm::sources::create))
        .route("/lead-sources/{id}", patch(crm::sources::update).delete(crm::sources::delete))
        .route("/leads", get(crm::leads::list).post(crm::leads::create))
        .route("/leads/{id}", get(crm::leads::get).patch(crm::leads::update).delete(crm::leads::delete))
        .route("/leads/{id}/assign", post(crm::leads::assign))
        .route("/leads/{id}/convert", post(crm::leads::convert))
        .route("/customers", get(crm::customers::list).post(crm::customers::create))
        .route("/customers/{id}", get(crm::customers::get).patch(crm::customers::update).delete(crm::customers::delete))
        .route("/customers/{id}/assign", post(crm::customers::assign))
        .route("/customers/{id}/contacts", post(crm::customers::add_contact))
        .route(
            "/customers/{id}/contacts/{contact_id}",
            patch(crm::customers::update_contact).delete(crm::customers::delete_contact),
        )
        .route("/customers/{id}/addresses", post(crm::customers::add_address))
        .route(
            "/customers/{id}/addresses/{address_id}",
            patch(crm::customers::update_address).delete(crm::customers::delete_address),
        )
        .route("/segments", get(crm::segments::list).post(crm::segments::create))
        .route("/segments/{id}", patch(crm::segments::update).delete(crm::segments::delete))
        .route("/crm/summary", get(crm::summary))
        .route("/crm/tags", get(crm::tags))
        .route("/crm/duplicates", get(crm::duplicates))
        .route("/crm/timeline", get(crm::activities::timeline))
        .route("/crm/activities", post(crm::activities::create))
        .route("/crm/activities/{id}", patch(crm::activities::update).delete(crm::activities::delete))
        .route("/sales/summary", get(sales::summary))
        .route("/pipelines", get(sales::pipelines::list).post(sales::pipelines::create))
        .route("/pipelines/{id}", patch(sales::pipelines::update).delete(sales::pipelines::delete))
        .route("/pipelines/{id}/stages", post(sales::pipelines::add_stage))
        .route("/pipelines/{id}/stage-order", put(sales::pipelines::reorder))
        .route("/pipeline-stages/{id}", patch(sales::pipelines::update_stage).delete(sales::pipelines::delete_stage))
        .route("/opportunities", get(sales::opportunities::list).post(sales::opportunities::create))
        .route("/opportunities/board", get(sales::opportunities::board))
        .route(
            "/opportunities/{id}",
            get(sales::opportunities::get).patch(sales::opportunities::update).delete(sales::opportunities::delete),
        )
        .route("/opportunities/{id}/move", post(sales::opportunities::move_card))
        .route("/opportunities/{id}/assign", post(sales::opportunities::assign))
        .route("/quotations", get(sales::quotations::list).post(sales::quotations::create))
        .route(
            "/quotations/{id}",
            get(sales::quotations::get).patch(sales::quotations::update).delete(sales::quotations::delete),
        )
        .route("/quotations/{id}/status", post(sales::quotations::set_status))
        .route("/quotations/{id}/order", post(sales::quotations::convert))
        .route("/sales-orders", get(sales::orders::list).post(sales::orders::create))
        .route("/sales-orders/{id}", get(sales::orders::get).patch(sales::orders::update))
        .route("/sales-orders/{id}/status", post(sales::orders::set_status))
        .route("/sales-targets", get(sales::targets::list).post(sales::targets::create))
        .route("/sales-targets/{id}", patch(sales::targets::update).delete(sales::targets::delete))
        .route("/work/summary", get(work::summary))
        .route("/projects", get(work::projects::list).post(work::projects::create))
        .route("/projects/{id}", get(work::projects::get).patch(work::projects::update).delete(work::projects::delete))
        .route("/projects/{id}/members", post(work::projects::add_member_route))
        .route("/projects/{id}/members/{user_id}", delete(work::projects::remove_member))
        .route("/projects/{id}/milestones", post(work::projects::create_milestone))
        .route("/projects/{id}/timeline", get(work::projects::timeline))
        .route("/milestones/{id}", patch(work::projects::update_milestone).delete(work::projects::delete_milestone))
        .route("/tasks", get(work::tasks::list).post(work::tasks::create))
        .route("/tasks/board", get(work::tasks::board))
        .route("/tasks/{id}", get(work::tasks::get).patch(work::tasks::update).delete(work::tasks::delete))
        .route("/tasks/{id}/move", post(work::tasks::move_card))
        .route("/tasks/{id}/assign", post(work::tasks::assign))
        .route("/tasks/{id}/dependencies", post(work::tasks::add_dependency))
        .route("/tasks/{id}/dependencies/{depends_on_id}", delete(work::tasks::remove_dependency))
        .route("/tasks/{id}/checklist", post(work::tasks::add_checklist_item))
        .route(
            "/checklist-items/{id}",
            patch(work::tasks::update_checklist_item).delete(work::tasks::delete_checklist_item),
        )
        .route("/tasks/{id}/comments", post(work::tasks::add_comment))
        .route("/task-comments/{id}", delete(work::tasks::delete_comment))
        .route("/tasks/{id}/timer", post(work::time::start))
        .route("/timer", get(work::time::current))
        .route("/timer/stop", post(work::time::stop))
        .route("/time-entries", get(work::time::list).post(work::time::create))
        .route("/time-entries/{id}", patch(work::time::update).delete(work::time::delete))
        .route("/custom/modules", get(custom::modules::list).post(custom::modules::create))
        .route(
            "/custom/modules/{key}",
            get(custom::modules::get).patch(custom::modules::update).delete(custom::modules::delete),
        )
        .route("/custom/modules/{key}/fields", post(custom::fields::create))
        .route("/custom/modules/{key}/fields/reorder", post(custom::fields::reorder))
        .route("/custom/fields/{id}", patch(custom::fields::update).delete(custom::fields::delete))
        .route("/custom/fields/{id}/archive", post(custom::fields::archive))
        .route("/custom/fields/{id}/restore", post(custom::fields::restore))
        .route("/custom/modules/{key}/records", get(custom::records::list).post(custom::records::create))
        .route(
            "/custom/records/{id}",
            get(custom::records::get).patch(custom::records::update).delete(custom::records::delete),
        )
        .route("/custom/modules/{key}/views", get(custom::views::list).post(custom::views::create))
        .route("/custom/entities/{entity}", get(custom::entity::fields))
        .route("/custom/views/{id}", patch(custom::views::update).delete(custom::views::delete))
        .route("/workflows", get(automation::workflows::list).post(automation::workflows::create))
        .route(
            "/workflows/{id}",
            get(automation::workflows::get).patch(automation::workflows::update).delete(automation::workflows::delete),
        )
        .route("/workflows/{id}/publish", post(automation::workflows::publish))
        .route("/workflows/{id}/activate", post(automation::workflows::activate))
        .route("/workflows/{id}/test", post(automation::workflows::test))
        .route("/workflows/{id}/runs", get(automation::workflows::runs))
        .route("/workflow-runs/{id}", get(automation::runs::get))
        .route("/workflow-runs/{id}/retry", post(automation::runs::retry))
        .route("/workflow-runs/{id}/cancel", post(automation::runs::cancel))
        .route("/approvals", get(automation::approvals::list))
        .route("/approvals/count", get(automation::approvals::count))
        .route("/approvals/{id}", get(automation::approvals::get))
        .route("/approvals/{id}/decide", post(automation::approvals::decide))
        .route("/analytics/catalog", get(analytics::catalog_list))
        .route("/analytics/query", post(analytics::query))
        .route("/analytics/drill", post(analytics::drill))
        .route("/analytics/export", post(analytics::export))
        .route("/analytics/forecast", post(analytics::forecast::forecast))
        .route("/dashboards", get(analytics::dashboards::list).post(analytics::dashboards::create))
        .route("/dashboards/home", get(analytics::dashboards::home))
        .route(
            "/dashboards/{id}",
            get(analytics::dashboards::get).patch(analytics::dashboards::update).delete(analytics::dashboards::delete),
        )
        .route("/dashboards/{id}/home", put(analytics::dashboards::set_home))
        .route("/dashboards/{id}/layout", put(analytics::dashboards::layout))
        .route("/dashboards/{id}/widgets", post(analytics::dashboards::add_widget))
        .route(
            "/dashboards/{id}/widgets/{widget_id}",
            patch(analytics::dashboards::update_widget).delete(analytics::dashboards::delete_widget),
        )
        .route("/assistant/status", get(assistant::status))
        .route("/assistant/conversations", get(assistant::list))
        .route("/assistant/conversations/{id}", get(assistant::get).patch(assistant::rename).delete(assistant::delete))
        .route("/documents", get(documents::list))
        .route("/documents/categories", get(documents::categories))
        .route("/documents/{id}", get(documents::get).patch(documents::update).delete(documents::delete))
        .route("/documents/{id}/versions/{version}/content", get(documents::content))
        .route("/notifications", get(notify::list))
        .route("/notifications/unread", get(notify::unread_count))
        .route("/notifications/read-all", post(notify::mark_all_read))
        .route("/notifications/preferences", get(notify::preferences).put(notify::save_preferences))
        .route("/notifications/{id}", delete(notify::dismiss))
        .route("/notifications/{id}/read", post(notify::mark_read))
        .route("/integrations/status", get(integrations::status::status))
        .route("/api-keys", get(integrations::api_keys::list).post(integrations::api_keys::create))
        .route("/api-keys/{id}/revoke", post(integrations::api_keys::revoke))
        .route("/webhooks", get(integrations::webhooks::list).post(integrations::webhooks::create))
        .route(
            "/webhooks/{id}",
            get(integrations::webhooks::get)
                .patch(integrations::webhooks::update)
                .delete(integrations::webhooks::delete),
        )
        .route("/webhooks/{id}/rotate-secret", post(integrations::webhooks::rotate_secret))
        .route("/webhooks/{id}/test", post(integrations::webhooks::test))
        .route("/webhooks/{id}/deliveries/{delivery_id}/redeliver", post(integrations::webhooks::redeliver))
        .route("/messaging/providers", get(integrations::messaging::providers))
        .route(
            "/messaging/providers/{channel}",
            put(integrations::messaging::save_provider).delete(integrations::messaging::delete_provider),
        )
        .route("/messaging/providers/{channel}/test", post(integrations::messaging::test_provider))
        .route("/messages", get(integrations::messaging::list).post(integrations::messaging::send_message))
        .route("/leads/export", get(integrations::exports::leads_csv))
        .route("/customers/export", get(integrations::exports::customers_csv))
        .route("/imports", get(integrations::imports::history))
        .route("/imports/fields", get(integrations::imports::fields))
        // The normal body and time limits cover every route above ...
        .layer(RequestBodyLimitLayer::new(state.config.max_body_bytes))
        .layer(TimeoutLayer::with_status_code(
            StatusCode::REQUEST_TIMEOUT,
            Duration::from_secs(state.config.request_timeout_secs),
        ))
        // ... while an answer may take several read-only lookups.
        .route("/assistant/messages", post(assistant::ask))
        .layer(RequestBodyLimitLayer::new(state.config.max_body_bytes))
        .layer(TimeoutLayer::with_status_code(
            StatusCode::REQUEST_TIMEOUT,
            assistant::ANSWER_TIMEOUT + Duration::from_secs(10),
        ))
        // ... and uploads and imports may be large and slow.
        .route("/documents", post(documents::upload))
        .route("/documents/{id}/versions", post(documents::add_version))
        .route("/imports/parse", post(integrations::imports::parse))
        .route("/imports", post(integrations::imports::run))
        .layer(axum::extract::DefaultBodyLimit::disable())
        .layer(RequestBodyLimitLayer::new(state.config.max_upload_bytes))
        .layer(TimeoutLayer::with_status_code(StatusCode::REQUEST_TIMEOUT, Duration::from_secs(300)))
        // Labels metrics with the route template (never raw ids).
        .route_layer(axum::middleware::from_fn(metrics::label_route))
        // A retried write with the same Idempotency-Key gets the first answer.
        .layer(axum::middleware::from_fn_with_state(state.clone(), idempotency::layer))
        // API keys turn into an authenticated person here, before any handler.
        .layer(axum::middleware::from_fn_with_state(state.clone(), integrations::api_keys::authenticate));

    let api: Router = Router::new()
        .route("/health/live", get(health::live))
        .route("/health/ready", get(health::ready))
        .route("/api/openapi.json", get(openapi::spec))
        .route("/metrics", get(metrics::scrape))
        .nest("/api/v1", api_v1)
        .route_layer(axum::middleware::from_fn(metrics::label_route))
        .fallback(|| async { AppError::NotFound })
        // Router::layer wraps one at a time; the last added runs first (outermost).
        .layer(cors)
        .layer(axum::middleware::from_fn(middleware::security_headers))
        .layer(axum::middleware::from_fn(middleware::request_context))
        .layer(SetSensitiveRequestHeadersLayer::new([header::AUTHORIZATION, header::COOKIE]))
        .with_state(state.clone());

    // The intelligence service reads on a user's behalf through the same
    // handlers (see `assistant::delegated`), so it gets the same checks.
    let inner = api.clone();
    Router::new()
        .route(
            "/internal/v1/delegated/{*rest}",
            any(move |State(st): State<AppState>, req: axum::extract::Request| {
                let api = inner.clone();
                async move { assistant::delegated(st, api, req).await }
            }),
        )
        .layer(TimeoutLayer::with_status_code(
            StatusCode::REQUEST_TIMEOUT,
            Duration::from_secs(state.config.request_timeout_secs),
        ))
        .with_state(state)
        .merge(api)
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
            HeaderName::from_static("x-file-name"),
            HeaderName::from_static(auth::CSRF_HEADER),
        ])
        .expose_headers([
            HeaderName::from_static("x-request-id"),
            HeaderName::from_static(idempotency::REPLAYED),
            header::ETAG,
            header::CONTENT_DISPOSITION,
        ])
        .max_age(Duration::from_secs(600))
}
