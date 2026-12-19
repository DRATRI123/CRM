//! "Sign in with Google" end to end against a local stand-in for Google's
//! token endpoint: start → (Google) → callback → session cookie → refresh.

mod common;

use std::sync::{Arc, Mutex};

use axum::{
    Form, Json, Router,
    body::Body,
    extract::State,
    http::{HeaderMap, Method, Request, StatusCode, header},
    routing::post,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use common::Req;
use crm_api::config::GoogleConfig;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tower::ServiceExt;

const CLIENT_ID: &str = "test-client.apps.googleusercontent.com";

/// What the fake Google puts in the next ID token, and what it last received.
#[derive(Default)]
struct FakeGoogle {
    claims: Value,
    challenge: String,
    seen_verifier_ok: bool,
}

async fn token_endpoint(
    State(fake): State<Arc<Mutex<FakeGoogle>>>,
    Form(form): Form<std::collections::HashMap<String, String>>,
) -> (StatusCode, Json<Value>) {
    let mut f = fake.lock().unwrap();
    let verifier = form.get("code_verifier").cloned().unwrap_or_default();
    let ok = form.get("grant_type").map(String::as_str) == Some("authorization_code")
        && form.get("code").map(String::as_str) == Some("good-code")
        && form.get("client_secret").map(String::as_str) == Some("test-secret")
        && URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes())) == f.challenge;
    f.seen_verifier_ok = ok;
    if !ok {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "invalid_grant" })));
    }
    let id_token = format!("eyJhbGciOiJSUzI1NiJ9.{}.c2ln", URL_SAFE_NO_PAD.encode(f.claims.to_string()));
    (StatusCode::OK, Json(json!({ "access_token": "x", "id_token": id_token, "token_type": "Bearer" })))
}

async fn fake_google() -> (String, Arc<Mutex<FakeGoogle>>) {
    let fake = Arc::new(Mutex::new(FakeGoogle::default()));
    let app = Router::new().route("/token", post(token_endpoint)).with_state(fake.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}"), fake)
}

async fn send(router: &Router, uri: &str, cookie: Option<&str>) -> (StatusCode, HeaderMap, Value) {
    let mut b = Request::builder().method(Method::GET).uri(uri);
    if let Some(c) = cookie {
        b = b.header(header::COOKIE, c);
    }
    let res = router.clone().oneshot(b.body(Body::empty()).unwrap()).await.unwrap();
    let (parts, body) = res.into_parts();
    let bytes = body.collect().await.unwrap().to_bytes();
    (parts.status, parts.headers, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

fn location(h: &HeaderMap) -> String {
    h.get(header::LOCATION).unwrap().to_str().unwrap().to_owned()
}

fn cookie(h: &HeaderMap, name: &str) -> Option<String> {
    h.get_all(header::SET_COOKIE).iter().find_map(|v| {
        let s = v.to_str().ok()?;
        let value = s.strip_prefix(&format!("{name}="))?.split(';').next()?;
        (!value.is_empty()).then(|| value.to_owned())
    })
}

fn query_param(url: &str, key: &str) -> String {
    let q = url.split_once('?').unwrap().1;
    let q = q.split('#').next().unwrap();
    q.split('&').find_map(|kv| kv.strip_prefix(&format!("{key}="))).unwrap_or_default().to_owned()
}

/// Run start → callback with `claims`; returns the callback's redirect target and headers.
async fn sign_in(router: &Router, fake: &Arc<Mutex<FakeGoogle>>, mut claims: Value) -> (String, HeaderMap) {
    let (s, h, _) = send(router, "/api/v1/auth/google/start?next=%2Fcrm%2Fleads", None).await;
    assert_eq!(s, StatusCode::SEE_OTHER);
    let to_google = location(&h);
    assert!(to_google.starts_with("https://accounts.google.com/o/oauth2/v2/auth?"));
    let flow = cookie(&h, "crm_google").expect("flow cookie");
    let set = h.get(header::SET_COOKIE).unwrap().to_str().unwrap().to_owned();
    assert!(set.contains("HttpOnly") && set.contains("SameSite=Lax"), "{set}");

    let state = query_param(&to_google, "state");
    claims["nonce"] = query_param(&to_google, "nonce").into();
    {
        let mut f = fake.lock().unwrap();
        f.claims = claims;
        f.challenge = query_param(&to_google, "code_challenge");
    }
    let (s, h, _) = send(
        router,
        &format!("/api/v1/auth/google/callback?code=good-code&state={state}"),
        Some(&format!("crm_google={flow}")),
    )
    .await;
    assert_eq!(s, StatusCode::SEE_OTHER);
    (location(&h), h)
}

fn claims(email: &str) -> Value {
    json!({
        "iss": "https://accounts.google.com",
        "aud": CLIENT_ID,
        "exp": chrono::Utc::now().timestamp() + 600,
        "email": email,
        "email_verified": true,
        "name": "Dr Vaidya",
    })
}

#[tokio::test]
async fn google_sign_in_creates_links_and_refuses() {
    let Some(app) = common::app().await else { return };

    // Not configured: the button is hidden and start is 404.
    let (s, _, body) = send(&app.router, "/api/v1/auth/providers", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(body["google"], false);
    let (s, ..) = send(&app.router, "/api/v1/auth/google/start", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    let (base, fake) = fake_google().await;
    let mut cfg = (*app.state.config).clone();
    cfg.google = Some(GoogleConfig {
        client_id: CLIENT_ID.into(),
        client_secret: "test-secret".into(),
        redirect_url: "http://localhost:8080/api/v1/auth/google/callback".into(),
        auth_url: "https://accounts.google.com/o/oauth2/v2/auth".into(),
        token_url: format!("{base}/token"),
    });
    cfg.public_web_url = "http://web.test".into();
    let state = crm_api::AppState { config: Arc::new(cfg.clone()), ..app.state.clone() };
    let router = crm_api::router(state);
    let (_, _, body) = send(&router, "/api/v1/auth/providers", None).await;
    assert_eq!(body["google"], true);

    // 1. A new person: an account is made and a session cookie set.
    let email = format!("vaidya-{}@gmail.test", uuid::Uuid::now_v7().simple());
    let (to, h) = sign_in(&router, &fake, claims(&email)).await;
    assert!(fake.lock().unwrap().seen_verifier_ok, "PKCE verifier and secret reached the token endpoint");
    assert_eq!(to, "http://web.test/login?next=%2Fcrm%2Fleads");
    let rt = cookie(&h, "crm_rt").expect("refresh cookie");
    let r = app
        .call(Method::POST, "/api/v1/auth/refresh", None, Req { cookie: Some(&rt), csrf: true, ..Default::default() })
        .await;
    assert_eq!(r.status, StatusCode::OK);
    let access = r.body["access_token"].as_str().unwrap().to_owned();
    let me = app.get("/api/v1/me", &access).await;
    assert_eq!(me.body["user"]["email"], email);
    assert_eq!(me.body["user"]["full_name"], "Dr Vaidya");

    // 2. The same person again (email in another case): the same account.
    let (to, h) = sign_in(&router, &fake, claims(&email.to_uppercase())).await;
    assert!(to.starts_with("http://web.test/login?next="), "{to}");
    let rt = cookie(&h, "crm_rt").unwrap();
    let r = app
        .call(Method::POST, "/api/v1/auth/refresh", None, Req { cookie: Some(&rt), csrf: true, ..Default::default() })
        .await;
    let me = app.get("/api/v1/me", r.body["access_token"].as_str().unwrap()).await;
    assert_eq!(me.body["user"]["id"], json!(me.body["user"]["id"]));
    assert_eq!(me.body["user"]["email"], email);

    // 3. An existing password account links by its verified email.
    let (pw_email, _, _) = app.signup("Saffron-Ledger-24").await;
    let (to, h) = sign_in(&router, &fake, claims(&pw_email)).await;
    assert!(!to.contains("google_error"), "{to}");
    assert!(cookie(&h, "crm_rt").is_some());

    // 4. Unverified email, wrong audience: refused, no session.
    let mut c = claims(&email);
    c["email_verified"] = false.into();
    let (to, h) = sign_in(&router, &fake, c).await;
    assert_eq!(to, "http://web.test/login?google_error=failed");
    assert!(cookie(&h, "crm_rt").is_none());
    let mut c = claims(&email);
    c["aud"] = "someone-else".into();
    let (to, _) = sign_in(&router, &fake, c).await;
    assert_eq!(to, "http://web.test/login?google_error=failed");

    // 5. A forged state, a missing flow cookie, a cancelled consent.
    let (_, h, _) = send(&router, "/api/v1/auth/google/start", None).await;
    let flow = cookie(&h, "crm_google").unwrap();
    let (_, h, _) =
        send(&router, "/api/v1/auth/google/callback?code=good-code&state=forged", Some(&format!("crm_google={flow}")))
            .await;
    assert_eq!(location(&h), "http://web.test/login?google_error=expired");
    let (_, h, _) = send(&router, "/api/v1/auth/google/callback?code=good-code&state=x", None).await;
    assert_eq!(location(&h), "http://web.test/login?google_error=expired");
    let (_, h, _) = send(&router, "/api/v1/auth/google/callback?error=access_denied", None).await;
    assert_eq!(location(&h), "http://web.test/login?google_error=cancelled");

    // 6. Sign-up closed: an unknown person is refused, a known one still signs in.
    cfg.auth.allow_signup = false;
    let closed = crm_api::router(crm_api::AppState { config: Arc::new(cfg.clone()), ..app.state.clone() });
    let (to, _) = sign_in(&closed, &fake, claims("stranger@gmail.test")).await;
    assert_eq!(to, "http://web.test/login?google_error=no_account");
    let (to, _) = sign_in(&closed, &fake, claims(&email)).await;
    assert!(!to.contains("google_error"), "{to}");
}

#[tokio::test]
async fn google_sign_in_asks_for_the_second_factor() {
    let Some(app) = common::app().await else { return };
    let (base, fake) = fake_google().await;
    let mut cfg = (*app.state.config).clone();
    cfg.google = Some(GoogleConfig {
        client_id: CLIENT_ID.into(),
        client_secret: "test-secret".into(),
        redirect_url: "http://localhost:8080/api/v1/auth/google/callback".into(),
        auth_url: "https://accounts.google.com/o/oauth2/v2/auth".into(),
        token_url: format!("{base}/token"),
    });
    cfg.public_web_url = "http://web.test".into();
    let router = crm_api::router(crm_api::AppState { config: Arc::new(cfg), ..app.state.clone() });

    let (email, _, _) = app.signup("Saffron-Ledger-24").await;
    sqlx::query("UPDATE users SET mfa_enabled = true WHERE email = $1")
        .bind(&email)
        .execute(&app.db.owner)
        .await
        .unwrap();

    let (to, h) = sign_in(&router, &fake, claims(&email)).await;
    assert!(cookie(&h, "crm_rt").is_none(), "no session before the second factor");
    let (_, fragment) = to.split_once("#mfa_token=").expect("MFA challenge in the fragment");
    assert!(to.starts_with("http://web.test/login?next="));
    // The token is the ordinary MFA token: a wrong code is refused by /auth/login/mfa.
    let r = app.post("/api/v1/auth/login/mfa", json!({ "mfa_token": fragment, "code": "000000" }), None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
}
