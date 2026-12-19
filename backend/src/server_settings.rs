//! Settings a platform administrator changes from the app: outgoing email,
//! "Sign in with Google" and the AI key. A value saved here wins over the
//! environment variable of the same purpose; clearing it falls back to the
//! environment.
//!
//! Values are sealed with the data key before they reach the database, are
//! cached in memory (reloaded after each change and every minute, so several
//! API servers agree), and are never sent back to the browser: the settings
//! page sees only whether each is set and non-secret parts (mail host, login,
//! sender, Google client ID, the last four characters of the AI key).

use std::{collections::HashMap, sync::RwLock, time::Duration};

use axum::{
    Json,
    extract::{Path, State},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;

use crate::{
    AppState,
    audit::{self, AuditEvent},
    auth::{AuthUser, invalid},
    config::{AuthConfig, GoogleConfig},
    db::{TenantContext, TenantTx},
    error::{AppError, AppResult},
    http::client::ClientMeta,
    mail::{Mailer, OutgoingMail},
};

/// The in-memory copy of the saved settings (plain text, never logged).
#[derive(Default)]
pub struct ServerSettings {
    values: RwLock<HashMap<String, String>>,
}

impl ServerSettings {
    pub fn get(&self, name: &str) -> Option<String> {
        self.values.read().expect("settings lock").get(name).cloned()
    }

    fn set_all(&self, values: HashMap<String, String>) {
        *self.values.write().expect("settings lock") = values;
    }
}

/// Read and open every saved value. A value no configured key opens is
/// skipped with a warning (as if it were not set).
pub async fn read_all(pool: &sqlx::PgPool, auth: &AuthConfig) -> anyhow::Result<HashMap<String, String>> {
    let mut tx = TenantTx::begin(pool, TenantContext::default()).await?;
    let rows: Vec<(String, Vec<u8>, Option<String>)> =
        sqlx::query_as("SELECT name, value_enc, key_id FROM server_settings_read()").fetch_all(tx.conn()).await?;
    tx.commit().await?;
    let mut out = HashMap::new();
    for (name, blob, key_id) in rows {
        match auth.open(key_id.as_deref(), &blob).ok().and_then(|p| String::from_utf8(p).ok()) {
            Some(v) => {
                out.insert(name, v);
            }
            None => tracing::warn!(setting = %name, "a saved server setting cannot be opened with the configured keys"),
        }
    }
    Ok(out)
}

impl AppState {
    /// Load the saved settings and apply them (the mailer is rebuilt).
    pub async fn reload_server_settings(&self) -> anyhow::Result<()> {
        let values = read_all(&self.pool, &self.config.auth).await?;
        self.server.set_all(values);
        if let Some(url) = self.smtp_url() {
            match Mailer::from_config(Some(&url), &self.mail_from()) {
                Ok(m) => {
                    self.mailer.replace(m);
                }
                Err(e) => tracing::error!(error = %e, "the saved email settings are not valid; email is not sent"),
            }
        } else {
            self.mailer.replace(Mailer::Log);
        }
        Ok(())
    }

    /// Reload every minute so all API servers follow a change made on one.
    pub fn spawn_settings_refresh(&self) -> tokio::task::JoinHandle<()> {
        let state = self.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(60));
            tick.tick().await;
            loop {
                tick.tick().await;
                if let Err(e) = state.reload_server_settings().await {
                    tracing::warn!(error = %e, "could not reload server settings");
                }
            }
        })
    }

    /// The SMTP URL in use: saved in the app, else `SMTP_URL`.
    pub fn smtp_url(&self) -> Option<String> {
        self.server.get("smtp_url").or_else(|| self.config.smtp_url.clone())
    }

    pub fn mail_from(&self) -> String {
        self.server.get("mail_from").unwrap_or_else(|| self.config.mail_from.clone())
    }

    /// Google sign-in: saved in the app, else `GOOGLE_CLIENT_ID` / `GOOGLE_CLIENT_SECRET`.
    pub fn google(&self) -> Option<GoogleConfig> {
        match (self.server.get("google_client_id"), self.server.get("google_client_secret")) {
            (Some(id), Some(secret)) => Some(self.config.google_urls.with(id, secret)),
            _ => self.config.google.clone(),
        }
    }

    /// An AI key saved in the app (sent to the intelligence service with each
    /// signed call); `None` means the service's own ANTHROPIC_API_KEY applies.
    pub fn anthropic_key(&self) -> Option<String> {
        self.server.get("anthropic_api_key")
    }
}

// ---------------------------------------------------------------------------
// HTTP

#[derive(Debug, Serialize, ToSchema)]
pub struct EmailSettings {
    pub configured: bool,
    /// `app` (saved here), `environment` (SMTP_URL) or null.
    pub source: Option<&'static str>,
    pub host: Option<String>,
    pub port: Option<u16>,
    /// `ssl` (port 465) or `starttls` (587).
    pub security: Option<String>,
    pub username: Option<String>,
    pub from: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct GoogleSettings {
    pub configured: bool,
    pub source: Option<&'static str>,
    pub client_id: Option<String>,
    /// Add exactly this as an "Authorized redirect URI" in Google Cloud.
    pub redirect_url: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AiSettings {
    pub configured: bool,
    pub source: Option<&'static str>,
    /// Last four characters of a key saved here.
    pub key_hint: Option<String>,
    /// The intelligence service is connected (INTELLIGENCE_URL); without it no key helps.
    pub service_connected: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ServerSettingsView {
    pub email: EmailSettings,
    pub google: GoogleSettings,
    pub ai: AiSettings,
    pub signup_open: bool,
}

async fn require_admin(state: &AppState, user: &AuthUser) -> AppResult<()> {
    let mut tx = TenantTx::begin(&state.pool, TenantContext::user_only(user.user_id)).await?;
    let admin: bool = sqlx::query_scalar("SELECT app_is_platform_admin()").fetch_one(tx.conn()).await?;
    tx.commit().await?;
    if admin {
        Ok(())
    } else {
        Err(AppError::Forbidden("only the server's administrator can change these settings".into()))
    }
}

fn source(app: bool, env: bool) -> Option<&'static str> {
    if app {
        Some("app")
    } else if env {
        Some("environment")
    } else {
        None
    }
}

fn view(state: &AppState) -> ServerSettingsView {
    let smtp = state.smtp_url();
    let parts = smtp.as_deref().and_then(SmtpParts::parse);
    let saved_key = state.anthropic_key();
    ServerSettingsView {
        email: EmailSettings {
            configured: smtp.is_some(),
            source: source(state.server.get("smtp_url").is_some(), state.config.smtp_url.is_some()),
            host: parts.as_ref().map(|p| p.host.clone()),
            port: parts.as_ref().map(|p| p.port),
            security: parts.as_ref().map(|p| if p.ssl { "ssl".into() } else { "starttls".into() }),
            username: parts.as_ref().and_then(|p| p.username.clone()),
            from: state.mail_from(),
        },
        google: GoogleSettings {
            configured: state.google().is_some(),
            source: source(state.server.get("google_client_id").is_some(), state.config.google.is_some()),
            client_id: state.google().map(|g| g.client_id),
            redirect_url: state.config.google_urls.redirect_url.clone(),
        },
        ai: AiSettings {
            configured: saved_key.is_some(),
            source: source(saved_key.is_some(), false),
            key_hint: saved_key.map(|k| k.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect()),
            service_connected: state.config.intelligence.is_some(),
        },
        signup_open: state.config.auth.allow_signup,
    }
}

/// The server-wide settings (platform administrators only).
#[utoipa::path(get, path = "/api/v1/server/settings", tag = "server",
    responses((status = 200, body = ServerSettingsView), (status = 403)))]
pub async fn get_settings(State(state): State<AppState>, user: AuthUser) -> AppResult<Json<ServerSettingsView>> {
    require_admin(&state, &user).await?;
    Ok(Json(view(&state)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct EmailInput {
    pub host: String,
    pub port: u16,
    /// `ssl` or `starttls`; default from the port.
    pub security: Option<String>,
    pub username: String,
    /// Omit to keep the saved password (when the server and login are unchanged).
    pub password: Option<String>,
    pub from_name: Option<String>,
    pub from_address: String,
    /// Send a test message here before saving; nothing is saved if it fails.
    /// Without it the server is still asked to accept the login.
    pub test_to: Option<String>,
    /// Save without checking with the mail server (for a computer that is offline now).
    #[serde(default)]
    pub skip_check: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct GoogleInput {
    pub client_id: String,
    /// Omit to keep the saved secret.
    pub client_secret: Option<String>,
    /// Save without asking Google to confirm the ID and secret.
    #[serde(default)]
    pub skip_check: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct AiInput {
    pub api_key: String,
    /// Save without asking Anthropic to confirm the key.
    #[serde(default)]
    pub skip_check: bool,
}

/// Save one section: `email`, `google` or `ai`.
#[utoipa::path(put, path = "/api/v1/server/settings/{section}", tag = "server",
    params(("section" = String, Path, description = "email, google or ai")),
    responses((status = 200, body = ServerSettingsView), (status = 403), (status = 422)))]
pub async fn put_section(
    State(state): State<AppState>,
    user: AuthUser,
    meta: ClientMeta,
    Path(section): Path<String>,
    Json(body): Json<serde_json::Value>,
) -> AppResult<Json<ServerSettingsView>> {
    require_admin(&state, &user).await?;
    state.limiter.hit(&format!("server-settings:{}", user.user_id), 30, Duration::from_secs(600)).await?;
    let values: Vec<(&str, String)> = match section.as_str() {
        "email" => {
            let input: EmailInput = parse(body)?;
            let (url, from) = email_values(&state, &input)?;
            if let Some(to) = input.test_to.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
                send_test(&url, &from, to).await?;
            } else if !input.skip_check {
                check_email_login(&url, &from).await?;
            }
            vec![("smtp_url", url), ("mail_from", from)]
        }
        "google" => {
            let input: GoogleInput = parse(body)?;
            let id = input.client_id.trim().to_owned();
            if !id.ends_with(".apps.googleusercontent.com") || id.contains(char::is_whitespace) || id.len() > 200 {
                return Err(invalid("client_id", "a Google client ID ends in .apps.googleusercontent.com"));
            }
            let secret = match input.client_secret.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()) {
                Some(s) => s,
                None => state
                    .server
                    .get("google_client_secret")
                    .ok_or_else(|| invalid("client_secret", "enter the client secret"))?,
            };
            if secret.contains(char::is_whitespace) || secret.len() > 200 {
                return Err(invalid("client_secret", "this does not look like a client secret"));
            }
            if !input.skip_check {
                check_google(&state.config.google_urls.with(id.clone(), secret.clone())).await?;
            }
            vec![("google_client_id", id), ("google_client_secret", secret)]
        }
        "ai" => {
            let input: AiInput = parse(body)?;
            let key = input.api_key.trim().to_owned();
            if !key.starts_with("sk-ant-") || key.contains(char::is_whitespace) || key.len() > 300 {
                return Err(invalid("api_key", "an Anthropic API key starts with sk-ant-"));
            }
            if !input.skip_check {
                check_anthropic_key(&state.config.anthropic_api_base, &key).await?;
            }
            vec![("anthropic_api_key", key)]
        }
        _ => return Err(AppError::NotFound),
    };
    store(&state, &user, &meta, &section, &values).await?;
    Ok(Json(view(&state)))
}

/// Remove a section saved in the app (the environment's value applies again, if any).
#[utoipa::path(delete, path = "/api/v1/server/settings/{section}", tag = "server",
    params(("section" = String, Path, description = "email, google or ai")),
    responses((status = 200, body = ServerSettingsView), (status = 403)))]
pub async fn delete_section(
    State(state): State<AppState>,
    user: AuthUser,
    meta: ClientMeta,
    Path(section): Path<String>,
) -> AppResult<Json<ServerSettingsView>> {
    require_admin(&state, &user).await?;
    let names: &[&str] = match section.as_str() {
        "email" => &["smtp_url", "mail_from"],
        "google" => &["google_client_id", "google_client_secret"],
        "ai" => &["anthropic_api_key"],
        _ => return Err(AppError::NotFound),
    };
    let mut tx = TenantTx::begin(&state.pool, TenantContext::user_only(user.user_id)).await?;
    sqlx::query("DELETE FROM server_settings WHERE name = ANY($1)")
        .bind(names.iter().map(|n| n.to_string()).collect::<Vec<_>>())
        .execute(tx.conn())
        .await?;
    record(&mut tx, &user, &meta, "server.settings.cleared", &section).await?;
    tx.commit().await?;
    state.reload_server_settings().await?;
    Ok(Json(view(&state)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct TestEmail {
    pub to: String,
}

/// Send a test email with the settings in use now.
#[utoipa::path(post, path = "/api/v1/server/settings/email/test", tag = "server", request_body = TestEmail,
    responses((status = 200), (status = 403), (status = 422)))]
pub async fn test_email(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<TestEmail>,
) -> AppResult<Json<serde_json::Value>> {
    require_admin(&state, &user).await?;
    state.limiter.hit(&format!("server-settings:test:{}", user.user_id), 10, Duration::from_secs(600)).await?;
    let url = state.smtp_url().ok_or_else(|| invalid("to", "email is not set up yet"))?;
    send_test(&url, &state.mail_from(), body.to.trim()).await?;
    Ok(Json(json!({ "sent": true })))
}

fn parse<T: serde::de::DeserializeOwned>(body: serde_json::Value) -> AppResult<T> {
    serde_json::from_value(body).map_err(|e| AppError::Validation(json!({ "body": e.to_string() })))
}

async fn store(
    state: &AppState,
    user: &AuthUser,
    meta: &ClientMeta,
    section: &str,
    values: &[(&str, String)],
) -> AppResult<()> {
    let auth = &state.config.auth;
    let mut tx = TenantTx::begin(&state.pool, TenantContext::user_only(user.user_id)).await?;
    for (name, value) in values {
        sqlx::query(
            "INSERT INTO server_settings (name, value_enc, key_id, updated_by) VALUES ($1, $2, $3, $4)
             ON CONFLICT (name) DO UPDATE SET value_enc = EXCLUDED.value_enc, key_id = EXCLUDED.key_id,
                    updated_by = EXCLUDED.updated_by, updated_at = now()",
        )
        .bind(name)
        .bind(auth.seal(value.as_bytes()))
        .bind(&auth.data_key_id)
        .bind(user.user_id)
        .execute(tx.conn())
        .await?;
    }
    record(&mut tx, user, meta, "server.settings.saved", section).await?;
    tx.commit().await?;
    state.reload_server_settings().await?;
    Ok(())
}

async fn record(tx: &mut TenantTx, user: &AuthUser, meta: &ClientMeta, action: &str, section: &str) -> AppResult<()> {
    audit::record(
        tx.conn(),
        &AuditEvent::new(action, "server_settings")
            .by_user(user.user_id)
            .changes(json!({ "section": section }))
            .request(meta.request_id.clone(), meta.ip, meta.user_agent.clone()),
    )
    .await?;
    Ok(())
}

/// The SMTP URL and sender for `input`, keeping the saved password when none is given.
fn email_values(state: &AppState, input: &EmailInput) -> AppResult<(String, String)> {
    let host = input.host.trim().to_ascii_lowercase();
    let host_ok = !host.is_empty()
        && host.len() <= 253
        && host.split('.').all(|l| !l.is_empty() && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'));
    if !host_ok {
        return Err(invalid("host", "enter the mail server's name, such as smtp.gmail.com"));
    }
    if input.port == 0 {
        return Err(invalid("port", "enter the port, usually 465 or 587"));
    }
    let ssl = match input.security.as_deref() {
        Some("ssl") => true,
        Some("starttls") => false,
        None => input.port == 465,
        Some(_) => return Err(invalid("security", "choose ssl or starttls")),
    };
    let username = input.username.trim().to_owned();
    if username.is_empty() || username.len() > 254 {
        return Err(invalid("username", "enter the login, usually the email address"));
    }
    let password = match input.password.as_deref().filter(|p| !p.is_empty()) {
        Some(p) => p.to_owned(),
        None => {
            let saved = state.server.get("smtp_url").as_deref().and_then(SmtpParts::parse);
            match saved {
                Some(s) if s.host == host && s.username.as_deref() == Some(username.as_str()) => {
                    s.password.ok_or_else(|| invalid("password", "enter the password"))?
                }
                _ => return Err(invalid("password", "enter the password")),
            }
        }
    };
    // Gmail shows App Passwords in groups of four; the spaces are not part of it.
    let password = if host == "smtp.gmail.com" { password.replace(' ', "") } else { password };
    let address = input.from_address.trim();
    if crate::auth::normalize_email(address).is_err() {
        return Err(invalid("from_address", "enter the address mail is sent from"));
    }
    let name: String = input
        .from_name
        .as_deref()
        .unwrap_or("")
        .chars()
        .filter(|c| !"<>,;:\\\"[]()@#$\r\n".contains(*c))
        .collect::<String>()
        .trim()
        .chars()
        .take(80)
        .collect();
    let from = if name.is_empty() { address.to_owned() } else { format!("{name} <{address}>") };
    let url = if ssl {
        format!("smtps://{}:{}@{host}:{}", pct(&username), pct(&password), input.port)
    } else {
        format!("smtp://{}:{}@{host}:{}?tls=required", pct(&username), pct(&password), input.port)
    };
    Mailer::from_config(Some(&url), &from)
        .map_err(|_| invalid("host", "these settings do not make a valid mail server address"))?;
    Ok((url, from))
}

async fn send_test(url: &str, from: &str, to: &str) -> AppResult<()> {
    if crate::auth::normalize_email(to).is_err() {
        return Err(invalid("test_to", "enter an email address for the test"));
    }
    let mailer =
        Mailer::from_config(Some(url), from).map_err(|_| invalid("host", "the mail server address is not valid"))?;
    let sent = tokio::time::timeout(
        Duration::from_secs(30),
        mailer.send(OutgoingMail {
            to: to.to_owned(),
            subject: "Ledger CRM: test email".into(),
            body: "Email from Ledger CRM works. Password resets, invitations and reminders will be sent from this address."
                .into(),
        }),
    )
    .await;
    match sent {
        Ok(Ok(())) => Ok(()),
        Ok(Err(e)) => Err(AppError::Validation(json!({ "test_to": describe_failure(&format!("{e:#}")) }))),
        Err(_) => Err(AppError::Validation(
            json!({ "test_to": "the mail server did not answer within 30 seconds; check the server name and port" }),
        )),
    }
}

async fn check_email_login(url: &str, from: &str) -> AppResult<()> {
    let mailer =
        Mailer::from_config(Some(url), from).map_err(|_| invalid("host", "the mail server address is not valid"))?;
    match tokio::time::timeout(Duration::from_secs(30), mailer.check_login()).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(e)) => {
            let message = describe_failure(&format!("{e:#}"));
            let field = if message.starts_with("could not connect") { "host" } else { "password" };
            Err(AppError::Validation(json!({ field: message })))
        }
        Err(_) => Err(AppError::Validation(
            json!({ "host": "the mail server did not answer within 30 seconds; check the server name and port" }),
        )),
    }
}

fn http_client() -> AppResult<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| AppError::Internal(e.into()))
}

#[derive(Debug, Default, Deserialize)]
struct OAuthError {
    #[serde(default)]
    error: String,
    #[serde(default)]
    error_description: String,
}

/// Ask Google whether it knows this client ID and secret: a made-up sign-in
/// code is exchanged, which Google answers with `invalid_client` when the
/// pair is wrong and `invalid_grant` (the code) when it is right.
async fn check_google(google: &GoogleConfig) -> AppResult<()> {
    let body = crate::auth::google::form_encode(&[
        ("grant_type", "authorization_code"),
        ("code", "ledger-crm-settings-check"),
        ("redirect_uri", google.redirect_url.as_str()),
        ("client_id", google.client_id.as_str()),
        ("client_secret", google.client_secret.as_str()),
    ]);
    let res = http_client()?
        .post(&google.token_url)
        .header(reqwest::header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header(reqwest::header::ACCEPT, "application/json")
        .body(body)
        .send()
        .await
        .map_err(|_| {
            invalid("client_id", "could not reach Google to check these; check the internet connection and try again")
        })?;
    let status = res.status();
    let answer: OAuthError = res.json().await.unwrap_or_default();
    google_verdict(status.as_u16(), &answer.error, &answer.error_description, &google.redirect_url)
}

fn google_verdict(status: u16, error: &str, description: &str, redirect_url: &str) -> AppResult<()> {
    match error {
        // The pair is right; only the made-up code is not.
        "invalid_grant" => Ok(()),
        "redirect_uri_mismatch" => Err(invalid(
            "client_id",
            &format!(
                "Google does not list {redirect_url} as an authorized redirect URI for this client; add it exactly"
            ),
        )),
        "deleted_client" => {
            Err(invalid("client_id", "this OAuth client was deleted in Google Cloud; create a new one"))
        }
        "invalid_client" | "unauthorized_client" => {
            let field =
                if description.to_ascii_lowercase().contains("not found") { "client_id" } else { "client_secret" };
            Err(invalid(
                field,
                "Google did not accept this client ID and secret; copy both again from the same OAuth client \
                 (Google Cloud, APIs & Services, Credentials, type Web application)",
            ))
        }
        _ if status == 401 => Err(invalid("client_secret", "Google did not accept this client ID and secret")),
        _ if (200..300).contains(&status) => Ok(()),
        _ => Err(invalid(
            "client_id",
            format!("Google answered {status} {}: {}", short(error), short(description)).trim_end_matches(": "),
        )),
    }
}

/// Ask Anthropic whether it accepts this key (listing models costs nothing).
async fn check_anthropic_key(base: &str, key: &str) -> AppResult<()> {
    let res = http_client()?
        .get(format!("{base}/v1/models?limit=1"))
        .header("x-api-key", key)
        .header("anthropic-version", "2023-06-01")
        .send()
        .await
        .map_err(|_| {
            invalid(
                "api_key",
                "could not reach Anthropic to check the key; check the internet connection and try again",
            )
        })?;
    match res.status().as_u16() {
        200..=299 => Ok(()),
        401 => Err(invalid(
            "api_key",
            "Anthropic did not accept this key; copy it again from console.anthropic.com (API keys), or create a new one",
        )),
        403 => Err(invalid("api_key", "this key is not allowed to use the API; check its workspace and permissions")),
        // Busy or rate-limited: the key was read, so it is accepted.
        429 | 529 => Ok(()),
        s => Err(invalid("api_key", &format!("Anthropic answered {s}; try again in a minute"))),
    }
}

fn short(s: &str) -> String {
    s.chars().take(240).collect()
}

/// What went wrong sending the test, in words an administrator can act on.
fn describe_failure(error: &str) -> String {
    let lower = error.to_ascii_lowercase();
    let detail = short(error);
    if lower.contains("535")
        || lower.contains("534")
        || lower.contains("authentication")
        || lower.contains("credentials")
    {
        format!("the mail server did not accept the login or password (for Gmail use an App Password): {detail}")
    } else if lower.contains("lookup address") || lower.contains("connection") || lower.contains("tls") {
        format!("could not connect to the mail server; check the server name, port and security: {detail}")
    } else {
        format!("the mail server refused the message: {detail}")
    }
}

/// Percent-encode a URL user-info part.
fn pct(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn unpct(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// The parts of an SMTP URL.
struct SmtpParts {
    ssl: bool,
    host: String,
    port: u16,
    username: Option<String>,
    password: Option<String>,
}

impl SmtpParts {
    fn parse(url: &str) -> Option<Self> {
        let (scheme, rest) = url.split_once("://")?;
        let ssl = scheme.eq_ignore_ascii_case("smtps");
        let (auth, hostport) = match rest.rsplit_once('@') {
            Some((a, h)) => (Some(a), h),
            None => (None, rest),
        };
        let hostport = hostport.split(['/', '?']).next()?;
        let (host, port) = match hostport.rsplit_once(':') {
            Some((h, p)) => (h.to_owned(), p.parse().ok()?),
            None => (hostport.to_owned(), if ssl { 465 } else { 587 }),
        };
        let (username, password) = match auth.map(|a| a.split_once(':').unwrap_or((a, ""))) {
            Some((u, p)) => (unpct(u), Some(p).filter(|p| !p.is_empty()).and_then(unpct)),
            None => (None, None),
        };
        Some(SmtpParts { ssl, host, port, username, password })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_failures_say_what_to_fix() {
        assert!(
            describe_failure("permanent error (535): 5.7.8 Username and Password not accepted")
                .contains("App Password")
        );
        assert!(
            describe_failure("Connection error: failed to lookup address information").starts_with("could not connect")
        );
        assert!(describe_failure("permanent error (550): mailbox unavailable").starts_with("the mail server refused"));
    }

    #[test]
    fn google_answers_become_advice() {
        let r = "http://localhost:8080/api/v1/auth/google/callback";
        assert!(google_verdict(400, "invalid_grant", "Bad Request", r).is_ok());
        for (status, error, field) in [
            (401, "invalid_client", "client_secret"),
            (401, "invalid_client", "client_id"),
            (400, "redirect_uri_mismatch", "client_id"),
            (401, "deleted_client", "client_id"),
            (401, "", "client_secret"),
        ] {
            let description =
                if field == "client_id" && error == "invalid_client" { "The OAuth client was not found." } else { "" };
            match google_verdict(status, error, description, r) {
                Err(AppError::Validation(v)) => assert!(v.get(field).is_some(), "{error}: {v}"),
                other => panic!("{error}: {other:?}"),
            }
        }
    }

    #[test]
    fn smtp_urls_round_trip() {
        let url = format!("smtps://{}:{}@smtp.gmail.com:465", pct("dr.clinic@gmail.com"), pct("p@ss:w/rd %x"));
        let p = SmtpParts::parse(&url).unwrap();
        assert!(p.ssl);
        assert_eq!((p.host.as_str(), p.port), ("smtp.gmail.com", 465));
        assert_eq!(p.username.as_deref(), Some("dr.clinic@gmail.com"));
        assert_eq!(p.password.as_deref(), Some("p@ss:w/rd %x"));
        let p = SmtpParts::parse("smtp://u%40x.com:pw@mail.x.com:587?tls=required").unwrap();
        assert!(!p.ssl);
        assert_eq!(p.port, 587);
        assert_eq!(p.username.as_deref(), Some("u@x.com"));
    }
}
