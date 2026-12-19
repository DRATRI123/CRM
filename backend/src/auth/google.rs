//! "Sign in with Google": the OpenID Connect authorization-code flow with
//! PKCE.
//!
//! 1. `GET /auth/google/start` stores `state`, the PKCE verifier and a nonce in
//!    a short-lived, encrypted, HttpOnly cookie and sends the browser to Google.
//! 2. Google sends the browser back to `GET /auth/google/callback`. The `state`
//!    must match the cookie; the code is exchanged at Google's token endpoint
//!    (with the client secret and the PKCE verifier) for an ID token.
//! 3. The ID token came straight from Google's token endpoint over TLS, so its
//!    signature need not be checked (OpenID Connect Core 3.1.3.7); its issuer,
//!    audience, expiry, nonce and `email_verified` are.
//! 4. The verified email finds the account (or creates one where sign-up is
//!    open), and the browser lands on the web app with the usual refresh
//!    cookie, or with an MFA challenge when the account has one.

use std::time::Duration;

use axum::{
    Json,
    extract::{Query, State},
    response::Redirect,
};
use axum_extra::extract::{
    CookieJar,
    cookie::{Cookie, SameSite},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::{
    audit::{self, AuditEvent},
    config::GoogleConfig,
    crypto,
    db::{TenantContext, TenantTx},
    error::{AppError, AppResult},
    http::{AppState, client::ClientMeta},
};

use super::{jwt, refresh_cookie, session};

const FLOW_COOKIE: &str = "crm_google";
const FLOW_COOKIE_PATH: &str = "/api/v1/auth/google";
const FLOW_TTL_MINUTES: i64 = 10;
const MFA_TOKEN_TTL_SECS: i64 = 300;
const MINUTE: Duration = Duration::from_secs(60);

/// Which sign-in methods this server offers (public).
#[derive(Debug, Serialize, ToSchema)]
pub struct AuthProviders {
    pub password: bool,
    pub google: bool,
    pub signup: bool,
}

#[utoipa::path(get, path = "/api/v1/auth/providers", tag = "auth",
    responses((status = 200, body = AuthProviders)))]
pub async fn providers(State(state): State<AppState>) -> Json<AuthProviders> {
    Json(AuthProviders { password: true, google: state.google().is_some(), signup: state.config.auth.allow_signup })
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct StartQuery {
    /// Page of the web app to open after signing in (a path such as `/crm/leads`).
    pub next: Option<String>,
}

/// What the flow cookie carries between start and callback (encrypted).
#[derive(Serialize, Deserialize)]
struct Flow {
    state: String,
    verifier: String,
    nonce: String,
    next: String,
    expires: i64,
}

/// Begin "Sign in with Google": redirects to Google.
#[utoipa::path(get, path = "/api/v1/auth/google/start", tag = "auth", params(StartQuery),
    responses((status = 303, description = "To Google's sign-in page"), (status = 404), (status = 429)))]
pub async fn start(
    State(state): State<AppState>,
    meta: ClientMeta,
    jar: CookieJar,
    Query(q): Query<StartQuery>,
) -> AppResult<(CookieJar, Redirect)> {
    let google = state.google().ok_or(AppError::NotFound)?;
    state.limiter.hit(&format!("google:start:ip:{}", meta.ip_key()), 30, 5 * MINUTE).await?;

    let flow = Flow {
        state: crypto::random_token(24),
        verifier: crypto::random_token(48),
        nonce: crypto::random_token(24),
        next: safe_next(q.next.as_deref()).to_owned(),
        expires: Utc::now().timestamp() + FLOW_TTL_MINUTES * 60,
    };
    let sealed = state.config.auth.seal(&serde_json::to_vec(&flow).expect("flow serialises"));
    let cookie = Cookie::build((FLOW_COOKIE, URL_SAFE_NO_PAD.encode(sealed)))
        .http_only(true)
        .secure(state.config.auth.secure_cookies)
        // Lax: the cookie must come back on Google's top-level redirect to the callback.
        .same_site(SameSite::Lax)
        .path(FLOW_COOKIE_PATH)
        .max_age(time::Duration::minutes(FLOW_TTL_MINUTES))
        .build();
    Ok((jar.add(cookie), Redirect::to(&authorization_url(&google, &flow))))
}

fn authorization_url(google: &GoogleConfig, flow: &Flow) -> String {
    let challenge = URL_SAFE_NO_PAD.encode(crypto::sha256(flow.verifier.as_bytes()));
    let params = [
        ("response_type", "code"),
        ("client_id", google.client_id.as_str()),
        ("redirect_uri", google.redirect_url.as_str()),
        ("scope", "openid email profile"),
        ("state", flow.state.as_str()),
        ("nonce", flow.nonce.as_str()),
        ("code_challenge", challenge.as_str()),
        ("code_challenge_method", "S256"),
        ("prompt", "select_account"),
    ];
    let sep = if google.auth_url.contains('?') { '&' } else { '?' };
    format!("{}{sep}{}", google.auth_url, form_encode(&params))
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct CallbackQuery {
    pub code: Option<String>,
    pub state: Option<String>,
    /// Set by Google when the person cancelled or the request was refused.
    pub error: Option<String>,
}

/// Where Google sends the browser back. Always redirects to the web app.
#[utoipa::path(get, path = "/api/v1/auth/google/callback", tag = "auth", params(CallbackQuery),
    responses((status = 303, description = "To the web app: signed in, an MFA challenge, or `/login?google_error=`")))]
pub async fn callback(
    State(state): State<AppState>,
    meta: ClientMeta,
    jar: CookieJar,
    Query(q): Query<CallbackQuery>,
) -> (CookieJar, Redirect) {
    let flow = read_flow(&state, &jar);
    let jar = jar.remove(Cookie::build(FLOW_COOKIE).path(FLOW_COOKIE_PATH).build());
    let web = state.config.public_web_url.trim_end_matches('/').to_owned();
    let fail = |jar: CookieJar, code: &str| (jar, Redirect::to(&format!("{web}/login?google_error={code}")));

    let Some(google) = state.google() else { return fail(jar, "not_configured") };
    if state.limiter.hit(&format!("google:callback:ip:{}", meta.ip_key()), 30, 5 * MINUTE).await.is_err() {
        return fail(jar, "rate_limited");
    }
    if q.error.is_some() {
        return fail(jar, "cancelled");
    }
    let Some(flow) = flow else { return fail(jar, "expired") };
    let (Some(code), Some(returned_state)) = (q.code, q.state) else { return fail(jar, "failed") };
    if !constant_eq(returned_state.as_bytes(), flow.state.as_bytes()) {
        return fail(jar, "expired");
    }

    let identity = match exchange_code(&google, &code, &flow).await {
        Ok(id) => id,
        Err(e) => {
            tracing::warn!(error = %e, "Google sign-in: code exchange or ID token check failed");
            // Google turned the saved client ID and secret down: say so, as it is fixed in Server setup.
            let rejected = format!("{e:#}").contains("invalid_client");
            return fail(jar, if rejected { "client_rejected" } else { "failed" });
        }
    };

    match sign_in(&state, &meta, &identity).await {
        Ok(Outcome::Session(issued)) => {
            let cfg = &state.config.auth;
            let jar = jar.add(refresh_cookie(issued.refresh_token, cfg.session_ttl_days, cfg.secure_cookies));
            let next = form_encode(&[("next", flow.next.as_str())]);
            (jar, Redirect::to(&format!("{web}/login?{next}")))
        }
        Ok(Outcome::Mfa(token)) => {
            // In the fragment, so it never reaches a server log.
            let next = form_encode(&[("next", flow.next.as_str())]);
            (jar, Redirect::to(&format!("{web}/login?{next}#mfa_token={token}")))
        }
        Ok(Outcome::Refused(code)) => fail(jar, code),
        Err(e) => {
            tracing::error!(error = %e, "Google sign-in failed");
            fail(jar, "failed")
        }
    }
}

fn read_flow(state: &AppState, jar: &CookieJar) -> Option<Flow> {
    let raw = jar.get(FLOW_COOKIE)?.value();
    let sealed = URL_SAFE_NO_PAD.decode(raw).ok()?;
    let plain = state.config.auth.open(None, &sealed).ok()?;
    let flow: Flow = serde_json::from_slice(&plain).ok()?;
    (flow.expires > Utc::now().timestamp()).then_some(flow)
}

/// The verified facts taken from Google's ID token.
#[derive(Debug)]
struct Identity {
    email: String,
    name: Option<String>,
}

#[derive(Deserialize)]
struct TokenResponse {
    id_token: Option<String>,
}

#[derive(Deserialize)]
struct IdClaims {
    iss: String,
    aud: Audience,
    exp: i64,
    nonce: Option<String>,
    email: Option<String>,
    #[serde(default)]
    email_verified: EmailVerified,
    name: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Audience {
    One(String),
    Many(Vec<String>),
}

/// Google sends a boolean; some libraries document a string.
#[derive(Deserialize, Default)]
#[serde(untagged)]
enum EmailVerified {
    Bool(bool),
    Text(String),
    #[default]
    Missing,
}

async fn exchange_code(google: &GoogleConfig, code: &str, flow: &Flow) -> anyhow::Result<Identity> {
    use anyhow::{Context, bail};
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let body = form_encode(&[
        ("grant_type", "authorization_code"),
        ("code", code),
        ("redirect_uri", google.redirect_url.as_str()),
        ("client_id", google.client_id.as_str()),
        ("client_secret", google.client_secret.as_str()),
        ("code_verifier", flow.verifier.as_str()),
    ]);
    let res = client
        .post(&google.token_url)
        .header(reqwest::header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header(reqwest::header::ACCEPT, "application/json")
        .body(body)
        .send()
        .await
        .context("could not reach Google's token endpoint")?;
    let status = res.status();
    if !status.is_success() {
        let text = res.text().await.unwrap_or_default();
        let reason: String = text.chars().take(300).collect();
        bail!("token endpoint answered {status}: {reason}");
    }
    let token: TokenResponse = res.json().await.context("token endpoint sent something other than JSON")?;
    let id_token = token.id_token.context("no id_token in the token response")?;
    verify_id_token(google, &id_token, &flow.nonce, Utc::now())
}

fn verify_id_token(google: &GoogleConfig, id_token: &str, nonce: &str, now: DateTime<Utc>) -> anyhow::Result<Identity> {
    use anyhow::{Context, bail};
    let payload = id_token.split('.').nth(1).context("the ID token is not a JWT")?;
    let bytes =
        URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).context("the ID token payload is not base64url")?;
    let claims: IdClaims = serde_json::from_slice(&bytes).context("the ID token payload is not the expected JSON")?;
    if claims.iss != "https://accounts.google.com" && claims.iss != "accounts.google.com" {
        bail!("unexpected issuer {}", claims.iss);
    }
    let audience_ok = match &claims.aud {
        Audience::One(a) => *a == google.client_id,
        Audience::Many(list) => list.contains(&google.client_id),
    };
    if !audience_ok {
        bail!("the ID token was issued to another client");
    }
    // A minute of leeway for clock drift.
    if claims.exp + 60 < now.timestamp() {
        bail!("the ID token has expired");
    }
    if !claims.nonce.as_deref().is_some_and(|n| constant_eq(n.as_bytes(), nonce.as_bytes())) {
        bail!("the ID token nonce does not match");
    }
    let verified = match claims.email_verified {
        EmailVerified::Bool(b) => b,
        EmailVerified::Text(t) => t.eq_ignore_ascii_case("true"),
        EmailVerified::Missing => false,
    };
    let email = claims.email.context("the ID token has no email (was the email scope granted?)")?;
    if !verified {
        bail!("Google has not verified this email address");
    }
    Ok(Identity { email, name: claims.name })
}

enum Outcome {
    Session(session::IssuedTokens),
    Mfa(String),
    Refused(&'static str),
}

#[derive(sqlx::FromRow)]
struct Account {
    id: Uuid,
    status: String,
    locked_until: Option<DateTime<Utc>>,
    mfa_enabled: bool,
}

async fn sign_in(state: &AppState, meta: &ClientMeta, identity: &Identity) -> Result<Outcome, AppError> {
    let cfg = &state.config.auth;
    let Ok(email) = super::normalize_email(&identity.email) else { return Ok(Outcome::Refused("failed")) };

    let mut tx = TenantTx::begin(&state.pool, TenantContext::default()).await?;
    let found: Option<Account> =
        sqlx::query_as("SELECT id, status, locked_until, mfa_enabled FROM auth_lookup_user($1)")
            .bind(&email)
            .fetch_optional(tx.conn())
            .await?;
    let account = match found {
        Some(a) => {
            tx.commit().await?;
            a
        }
        None if !cfg.allow_signup => {
            session::record_login(tx.conn(), None, &email, false, Some("bad_credentials"), meta).await?;
            tx.commit().await?;
            return Ok(Outcome::Refused("no_account"));
        }
        None => {
            let id = Uuid::now_v7();
            let fallback = email.split('@').next().unwrap_or("New user").to_owned();
            let name: String = identity
                .name
                .as_deref()
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .unwrap_or(&fallback)
                .chars()
                .take(200)
                .collect();
            // No password: this account signs in with Google (or sets a password with "Forgot password").
            sqlx::query("SELECT auth_register_user($1, $2, $3, NULL, 'en')")
                .bind(id)
                .bind(&email)
                .bind(&name)
                .execute(tx.conn())
                .await?;
            tx.commit().await?;
            let mut tx = TenantTx::begin(&state.pool, TenantContext::user_only(id)).await?;
            audit::record(
                tx.conn(),
                &AuditEvent::new("auth.user.registered", "user").by_user(id).resource(id).request(
                    meta.request_id.clone(),
                    meta.ip,
                    meta.user_agent.clone(),
                ),
            )
            .await?;
            tx.commit().await?;
            Account { id, status: "active".into(), locked_until: None, mfa_enabled: false }
        }
    };

    let mut tx = TenantTx::begin(&state.pool, TenantContext::user_only(account.id)).await?;
    if account.status != "active" {
        session::record_login(tx.conn(), Some(account.id), &email, false, Some("disabled"), meta).await?;
        tx.commit().await?;
        return Ok(Outcome::Refused("disabled"));
    }
    if account.locked_until.is_some_and(|t| t > Utc::now()) {
        session::record_login(tx.conn(), Some(account.id), &email, false, Some("locked"), meta).await?;
        tx.commit().await?;
        return Ok(Outcome::Refused("locked"));
    }
    if account.mfa_enabled {
        tx.commit().await?;
        return Ok(Outcome::Mfa(jwt::issue(
            &cfg.jwt_secret,
            jwt::TokenKind::Mfa,
            account.id,
            None,
            MFA_TOKEN_TTL_SECS,
        )));
    }
    let issued = session::create(tx.conn(), cfg, account.id, meta).await?;
    audit::record(
        tx.conn(),
        &AuditEvent::new("auth.login.google", "user").by_user(account.id).resource(account.id).request(
            meta.request_id.clone(),
            meta.ip,
            meta.user_agent.clone(),
        ),
    )
    .await?;
    tx.commit().await?;
    Ok(Outcome::Session(issued))
}

/// A path inside the web app; anything else becomes `/`.
fn safe_next(next: Option<&str>) -> &str {
    match next {
        Some(n) if n.starts_with('/') && !n.starts_with("//") && !n.starts_with("/\\") && n.len() <= 500 => n,
        _ => "/",
    }
}

fn constant_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// `application/x-www-form-urlencoded`.
pub(crate) fn form_encode(pairs: &[(&str, &str)]) -> String {
    fn enc(s: &str, out: &mut String) {
        for b in s.bytes() {
            match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => out.push(b as char),
                b' ' => out.push('+'),
                _ => out.push_str(&format!("%{b:02X}")),
            }
        }
    }
    let mut out = String::new();
    for (i, (k, v)) in pairs.iter().enumerate() {
        if i > 0 {
            out.push('&');
        }
        enc(k, &mut out);
        out.push('=');
        enc(v, &mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn google() -> GoogleConfig {
        GoogleConfig {
            client_id: "client-1.apps.googleusercontent.com".into(),
            client_secret: "secret".into(),
            redirect_url: "http://localhost:8080/api/v1/auth/google/callback".into(),
            auth_url: "https://accounts.google.com/o/oauth2/v2/auth".into(),
            token_url: "https://oauth2.googleapis.com/token".into(),
        }
    }

    fn token(claims: serde_json::Value) -> String {
        format!("eyJhbGciOiJSUzI1NiJ9.{}.sig", URL_SAFE_NO_PAD.encode(claims.to_string()))
    }

    fn claims() -> serde_json::Value {
        serde_json::json!({
            "iss": "https://accounts.google.com",
            "aud": "client-1.apps.googleusercontent.com",
            "exp": Utc::now().timestamp() + 600,
            "nonce": "n1",
            "email": "Dr.Clinic@gmail.com",
            "email_verified": true,
            "name": "Dr Clinic",
        })
    }

    #[test]
    fn accepts_a_good_id_token() {
        let id = verify_id_token(&google(), &token(claims()), "n1", Utc::now()).unwrap();
        assert_eq!(id.email, "Dr.Clinic@gmail.com");
        assert_eq!(id.name.as_deref(), Some("Dr Clinic"));
    }

    #[test]
    fn rejects_bad_id_tokens() {
        let g = google();
        let now = Utc::now();
        let with = |k: &str, v: serde_json::Value| {
            let mut c = claims();
            c[k] = v;
            token(c)
        };
        assert!(verify_id_token(&g, &with("iss", "https://evil.example".into()), "n1", now).is_err());
        assert!(verify_id_token(&g, &with("aud", "other-client".into()), "n1", now).is_err());
        assert!(verify_id_token(&g, &with("exp", (now.timestamp() - 3600).into()), "n1", now).is_err());
        assert!(verify_id_token(&g, &with("email_verified", false.into()), "n1", now).is_err());
        assert!(verify_id_token(&g, &token(claims()), "other-nonce", now).is_err());
        assert!(verify_id_token(&g, "not-a-jwt", "n1", now).is_err());
        let mut no_email = claims();
        no_email.as_object_mut().unwrap().remove("email");
        assert!(verify_id_token(&g, &token(no_email), "n1", now).is_err());
        // A list audience that names us is fine; "true" as a string is accepted.
        let ok = with("aud", serde_json::json!(["x", "client-1.apps.googleusercontent.com"]));
        assert!(verify_id_token(&g, &ok, "n1", now).is_ok());
        assert!(verify_id_token(&g, &with("email_verified", "true".into()), "n1", now).is_ok());
    }

    #[test]
    fn authorization_url_carries_pkce_and_state() {
        let flow =
            Flow { state: "st".into(), verifier: "ver".into(), nonce: "no".into(), next: "/".into(), expires: 0 };
        let url = authorization_url(&google(), &flow);
        assert!(url.starts_with("https://accounts.google.com/o/oauth2/v2/auth?response_type=code&"));
        assert!(url.contains("&state=st&nonce=no&"));
        assert!(url.contains("&code_challenge_method=S256"));
        assert!(url.contains("scope=openid+email+profile"));
        assert!(url.contains("redirect_uri=http%3A%2F%2Flocalhost%3A8080%2Fapi%2Fv1%2Fauth%2Fgoogle%2Fcallback"));
        let challenge = URL_SAFE_NO_PAD.encode(crypto::sha256(b"ver"));
        assert!(url.contains(&format!("code_challenge={challenge}")));
    }

    #[test]
    fn next_stays_inside_the_app() {
        assert_eq!(safe_next(Some("/crm/leads?x=1")), "/crm/leads?x=1");
        assert_eq!(safe_next(Some("//evil.example")), "/");
        assert_eq!(safe_next(Some("https://evil.example")), "/");
        assert_eq!(safe_next(Some("/\\evil")), "/");
        assert_eq!(safe_next(None), "/");
    }
}
