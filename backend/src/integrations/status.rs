//! What this server has set up — email, Google sign-in, the AI service,
//! file storage, shared rate limiting — and this company's messaging
//! providers. For administrators deciding what to set up next; reports only
//! whether each is on and non-secret details (a host name, never a password,
//! key or token).

use std::time::Duration;

use axum::{Json, extract::State};
use serde::Serialize;
use serde_json::json;
use utoipa::ToSchema;

use crate::{
    AppState,
    analytics::forecast::call_with_timeout,
    authz::catalog::{INTEGRATIONS_API_KEYS_MANAGE, INTEGRATIONS_PROVIDERS_CONFIGURE, INTEGRATIONS_WEBHOOKS_MANAGE},
    company::CompanyCtx,
    config::{Config, StorageConfig},
    error::{AppError, AppResult},
};

#[derive(Debug, Serialize, ToSchema)]
pub struct ServiceStatus {
    /// Stable id: `email`, `google_sign_in`, `ai`, `storage`, `rate_limiting`, `sms`, `whatsapp`.
    pub id: &'static str,
    pub configured: bool,
    /// Non-secret detail, such as the mail server's host or the storage kind.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct IntegrationStatus {
    /// Server-wide, set by whoever runs the server.
    pub server: Vec<ServiceStatus>,
    /// This company's own connections.
    pub company: Vec<ServiceStatus>,
    pub signup_open: bool,
}

#[utoipa::path(get, path = "/api/v1/integrations/status", tag = "integrations",
    responses((status = 200, body = IntegrationStatus), (status = 403)))]
pub async fn status(State(state): State<AppState>, mut ctx: CompanyCtx) -> AppResult<Json<IntegrationStatus>> {
    ctx.require_signed_in()?;
    let allowed = [&INTEGRATIONS_PROVIDERS_CONFIGURE, &INTEGRATIONS_WEBHOOKS_MANAGE, &INTEGRATIONS_API_KEYS_MANAGE]
        .iter()
        .any(|p| ctx.principal.decide(p).is_allowed());
    if !allowed {
        return Err(AppError::Forbidden("only people who manage integrations can see the server setup".into()));
    }
    let providers: Vec<(String, String, bool, Option<bool>)> =
        sqlx::query_as("SELECT channel, provider, is_active, last_test_ok FROM messaging_providers ORDER BY channel")
            .fetch_all(ctx.tx.conn())
            .await?;
    ctx.commit().await?;

    let ai = match &state.config.intelligence {
        None => ServiceStatus { id: "ai", configured: false, detail: Some("no intelligence service".into()) },
        Some(_) => {
            let answer =
                call_with_timeout(&state, "/internal/v1/assistant/status", &json!({}), Duration::from_secs(5)).await;
            match answer {
                Ok(v) if v["available"].as_bool() == Some(true) => {
                    ServiceStatus { id: "ai", configured: true, detail: None }
                }
                Ok(_) => ServiceStatus { id: "ai", configured: false, detail: Some("no AI key".into()) },
                Err(_) => ServiceStatus { id: "ai", configured: false, detail: Some("service not reachable".into()) },
            }
        }
    };

    let company = ["sms", "whatsapp"]
        .into_iter()
        .map(|channel| match providers.iter().find(|p| p.0 == channel) {
            Some((_, provider, active, test)) => ServiceStatus {
                id: channel,
                configured: *active,
                detail: Some(format!(
                    "{provider}{}",
                    match (active, test) {
                        (false, _) => ", switched off",
                        (true, Some(false)) => ", last test failed",
                        _ => "",
                    }
                )),
            },
            None => ServiceStatus { id: channel, configured: false, detail: None },
        })
        .collect();

    Ok(Json(IntegrationStatus {
        server: server_services(&state.config, state.smtp_url(), state.google().is_some(), ai),
        company,
        signup_open: state.config.auth.allow_signup,
    }))
}

fn server_services(cfg: &Config, smtp: Option<String>, google: bool, ai: ServiceStatus) -> Vec<ServiceStatus> {
    vec![
        ServiceStatus { id: "email", configured: smtp.is_some(), detail: smtp.as_deref().and_then(smtp_host) },
        ServiceStatus { id: "google_sign_in", configured: google, detail: None },
        ai,
        ServiceStatus {
            id: "storage",
            configured: true,
            detail: Some(match &cfg.storage {
                StorageConfig::Fs { .. } => "files on this server".into(),
                StorageConfig::S3 { endpoint, .. } => format!("S3 at {}", host_of(endpoint)),
            }),
        },
        ServiceStatus { id: "rate_limiting", configured: cfg.redis_url.is_some(), detail: None },
    ]
}

/// The host of an SMTP URL, without the user name or password.
fn smtp_host(url: &str) -> Option<String> {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let rest = rest.rsplit_once('@').map_or(rest, |(_, r)| r);
    let host = rest.split(['/', '?']).next()?.trim();
    (!host.is_empty()).then(|| host.to_owned())
}

fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let rest = rest.rsplit_once('@').map_or(rest, |(_, r)| r);
    rest.split('/').next().unwrap_or_default().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smtp_host_never_shows_credentials() {
        assert_eq!(
            smtp_host("smtps://me%40gmail.com:app@pass@smtp.gmail.com:465").as_deref(),
            Some("smtp.gmail.com:465")
        );
        assert_eq!(smtp_host("smtp://mail.example.com:587?tls=required").as_deref(), Some("mail.example.com:587"));
        assert_eq!(smtp_host("smtps://"), None);
        assert_eq!(host_of("https://key:secret@s3.example.com/bucket"), "s3.example.com");
    }
}
