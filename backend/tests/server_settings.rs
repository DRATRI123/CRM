//! Server settings saved from the app: administrators only, sealed at rest,
//! never echoed back, and used at once (Google sign-in appears).

mod common;

use axum::{
    Form, Json, Router,
    http::{HeaderMap, Method, StatusCode},
    routing::{get, post},
};
use common::Req;
use serde_json::{Value, json};

const PW: &str = "Saffron-Ledger-24";

/// Google's token endpoint: it knows one secret, and never the made-up code.
async fn token(Form(f): Form<std::collections::HashMap<String, String>>) -> (StatusCode, Json<Value>) {
    if f.get("client_secret").map(String::as_str) == Some("GOCSPX-topsecret") {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "invalid_grant", "error_description": "Malformed auth code." })),
        )
    } else {
        (StatusCode::UNAUTHORIZED, Json(json!({ "error": "invalid_client", "error_description": "Unauthorized" })))
    }
}

/// Anthropic's model list: one key works.
async fn models(headers: HeaderMap) -> (StatusCode, Json<Value>) {
    match headers.get("x-api-key").and_then(|v| v.to_str().ok()) {
        Some("sk-ant-api03-secretkey-WXYZ") if headers.contains_key("anthropic-version") => {
            (StatusCode::OK, Json(json!({ "data": [] })))
        }
        _ => (StatusCode::UNAUTHORIZED, Json(json!({ "type": "error", "error": { "type": "authentication_error" } }))),
    }
}

async fn fake_services() -> String {
    let app = Router::new().route("/token", post(token)).route("/v1/models", get(models));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

#[tokio::test]
async fn administrators_set_up_email_google_and_ai_in_the_app() {
    let base = fake_services().await;
    // SAFETY: the only test in this binary; set before the configuration is read.
    unsafe {
        std::env::set_var("GOOGLE_TOKEN_URL", format!("{base}/token"));
        std::env::set_var("ANTHROPIC_API_BASE", &base);
    }
    let Some(app) = common::app().await else { return };
    let (admin_email, admin, _) = app.signup(PW).await;
    let (_, someone, _) = app.signup(PW).await;
    sqlx::query("UPDATE users SET is_platform_admin = true WHERE email = $1")
        .bind(&admin_email)
        .execute(&app.db.owner)
        .await
        .unwrap();
    sqlx::query("DELETE FROM server_settings").execute(&app.db.owner).await.unwrap();

    let put = |token: &str, section: &str, body: serde_json::Value| {
        let token = token.to_owned();
        let uri = format!("/api/v1/server/settings/{section}");
        let app = &app;
        async move { app.call(Method::PUT, &uri, Some(body), Req { bearer: Some(&token), ..Default::default() }).await }
    };

    // Only an administrator.
    assert_eq!(app.get("/api/v1/server/settings", &someone).await.status, StatusCode::FORBIDDEN);
    let r = put(&someone, "ai", json!({ "api_key": "sk-ant-api03-aaaaaaaaaaaa" })).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);

    let r = app.get("/api/v1/server/settings", &admin).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["google"]["configured"], false);
    assert_eq!(r.body["google"]["redirect_url"], "http://localhost:8080/api/v1/auth/google/callback");

    // Google: checked, saved, and sign-in is offered at once.
    let r = put(&admin, "google", json!({ "client_id": "not-a-client", "client_secret": "x" })).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    // Checked with Google: a wrong secret is turned away and nothing is saved.
    let r = put(
        &admin,
        "google",
        json!({ "client_id": "123-abc.apps.googleusercontent.com", "client_secret": "GOCSPX-wrong" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(r.body.to_string().contains("Google did not accept"), "{:?}", r.body);
    assert!(app.state.google().is_none());
    let r = put(
        &admin,
        "google",
        json!({ "client_id": "123-abc.apps.googleusercontent.com", "client_secret": "GOCSPX-topsecret" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["google"]["source"], "app");
    assert_eq!(r.body["google"]["client_id"], "123-abc.apps.googleusercontent.com");
    let p = app.call(Method::GET, "/api/v1/auth/providers", None, Req::default()).await;
    assert_eq!(p.body["google"], true);
    // A new client ID with the secret left out keeps the saved secret.
    let r = put(&admin, "google", json!({ "client_id": "456-def.apps.googleusercontent.com" })).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(app.state.google().unwrap().client_secret, "GOCSPX-topsecret");

    // AI key: checked with Anthropic, and only its last four characters come back.
    let r = put(&admin, "ai", json!({ "api_key": "sk-ant-api03-revoked-0000" })).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(r.body.to_string().contains("did not accept this key"), "{:?}", r.body);
    assert!(app.state.anthropic_key().is_none());
    let r = put(&admin, "ai", json!({ "api_key": "sk-ant-api03-secretkey-WXYZ" })).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["ai"]["key_hint"], "WXYZ");
    assert_eq!(app.state.anthropic_key().as_deref(), Some("sk-ant-api03-secretkey-WXYZ"));

    // Email: validated, the password never shown, kept when not re-entered.
    let mail = json!({ "host": "smtp.gmail.com", "port": 465, "username": "dr.clinic@gmail.com",
                       "password": "abcd efgh ijkl mnop", "from_name": "Shree <Clinic>", "from_address": "dr.clinic@gmail.com",
                       "skip_check": true });
    let r = put(
        &admin,
        "email",
        json!({ "host": "bad host!", "port": 465, "username": "x", "password": "y", "from_address": "a@b.co" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    // The login is checked with the mail server before saving: none answers here.
    let unreachable = json!({ "host": "localhost", "port": 1, "username": "a@b.co", "password": "pw",
                              "from_address": "a@b.co" });
    let r = put(&admin, "email", unreachable).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(r.body.to_string().contains("could not connect"), "{:?}", r.body);
    assert!(app.state.smtp_url().is_none());
    // Saved without the check (as on a computer that is offline now).
    let r = put(&admin, "email", mail.clone()).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["email"]["host"], "smtp.gmail.com");
    assert_eq!(r.body["email"]["security"], "ssl");
    assert_eq!(r.body["email"]["username"], "dr.clinic@gmail.com");
    assert_eq!(r.body["email"]["from"], "Shree Clinic <dr.clinic@gmail.com>");
    assert_eq!(
        app.state.smtp_url().as_deref(),
        Some("smtps://dr.clinic%40gmail.com:abcdefghijklmnop@smtp.gmail.com:465"),
        "Gmail App Password spaces dropped"
    );
    let mut again = mail.clone();
    again.as_object_mut().unwrap().remove("password");
    again["from_name"] = "Shree Ayurveda".into();
    let r = put(&admin, "email", again.clone()).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert!(app.state.smtp_url().unwrap().contains(":abcdefghijklmnop@"));
    again["username"] = "other@gmail.com".into();
    assert_eq!(
        put(&admin, "email", again).await.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "new login needs its password"
    );

    // Nothing secret in any answer, nor in the database in the clear.
    let text = app.get("/api/v1/server/settings", &admin).await.body.to_string();
    for secret in ["GOCSPX-topsecret", "secretkey", "abcdefghijklmnop", "abcd efgh"] {
        assert!(!text.contains(secret), "{secret} leaked: {text}");
    }
    let blobs: Vec<Vec<u8>> =
        sqlx::query_scalar("SELECT value_enc FROM server_settings").fetch_all(&app.db.owner).await.unwrap();
    assert_eq!(blobs.len(), 5);
    for b in &blobs {
        assert!(!String::from_utf8_lossy(b).contains("topsecret"));
    }
    // The runtime role sees no rows unless it acts as an administrator.
    let visible: i64 = sqlx::query_scalar("SELECT count(*) FROM server_settings").fetch_one(&app.db.app).await.unwrap();
    assert_eq!(visible, 0);

    // A fresh server instance picks the saved values up.
    let fresh = crm_api::AppState { server: Default::default(), ..app.state.clone() };
    assert!(fresh.google().is_none());
    fresh.reload_server_settings().await.unwrap();
    assert_eq!(fresh.google().unwrap().client_id, "456-def.apps.googleusercontent.com");

    // Clearing falls back to the environment (none here).
    for section in ["google", "ai", "email"] {
        let r = app
            .call(
                Method::DELETE,
                &format!("/api/v1/server/settings/{section}"),
                None,
                Req { bearer: Some(&admin), ..Default::default() },
            )
            .await;
        assert_eq!(r.status, StatusCode::OK);
    }
    assert!(app.state.google().is_none());
    assert!(app.state.smtp_url().is_none());
    let p = app.call(Method::GET, "/api/v1/auth/providers", None, Req::default()).await;
    assert_eq!(p.body["google"], false);
}
