//! AI assistant: red-team tests for the delegated read path, plus the
//! conversation endpoints.
//!
//! A stub intelligence service stands in for the Python one. It captures the
//! delegation token the core hands out, and the tests then try every way of
//! misusing that token against `/internal/v1/delegated/*`. The rule under
//! test: the assistant can never read what the asking user could not.

mod common;

use std::sync::{Arc, Mutex};

use axum::{
    Json, Router,
    body::Body,
    http::{Method, Request, StatusCode},
    routing::post,
};
use common::{Req, Res, TestApp};
use crm_api::{AppState, auth::jwt, config::IntelligenceConfig, internal_auth, router};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use uuid::Uuid;

const PW: &str = "Saffron-Ledger-24";
const SECRET: &[u8] = b"assistant-test-secret-assistant-test-secret";

async fn call(
    app: &TestApp,
    router: &Router,
    method: Method,
    uri: &str,
    token: &str,
    co: Uuid,
    body: Option<Value>,
) -> Res {
    let mut b = Request::builder()
        .method(method)
        .uri(uri)
        .header("authorization", format!("Bearer {token}"))
        .header("x-company-id", co.to_string());
    let req = match body {
        Some(v) => b.header("content-type", "application/json").body(Body::from(v.to_string())).unwrap(),
        None => {
            b = b.header("x-request-id", "t");
            b.body(Body::empty()).unwrap()
        }
    };
    let _ = app;
    send(router, req).await
}

async fn send(router: &Router, req: Request<Body>) -> Res {
    let res = router.clone().oneshot(req).await.unwrap();
    let (parts, body) = res.into_parts();
    let bytes = body.collect().await.unwrap().to_bytes();
    Res { status: parts.status, headers: parts.headers, body: serde_json::from_slice(&bytes).unwrap_or(Value::Null) }
}

/// A delegated request signed like the intelligence service signs it.
struct Delegated<'a> {
    method: Method,
    path: &'a str,
    body: Option<Value>,
    token: Option<&'a str>,
    secret: &'a [u8],
    ts_offset: i64,
    company_header: Option<Uuid>,
}

impl<'a> Delegated<'a> {
    fn get(path: &'a str, token: &'a str) -> Self {
        Self {
            method: Method::GET,
            path,
            body: None,
            token: Some(token),
            secret: SECRET,
            ts_offset: 0,
            company_header: None,
        }
    }
    fn post(path: &'a str, token: &'a str, body: Value) -> Self {
        Self { method: Method::POST, body: Some(body), ..Self::get(path, token) }
    }
    async fn send(self, router: &Router) -> Res {
        let full = format!("/internal/v1/delegated/{}", self.path);
        let bytes = self.body.map(|b| b.to_string().into_bytes()).unwrap_or_default();
        let ts = chrono::Utc::now().timestamp() + self.ts_offset;
        let sig = internal_auth::sign(self.secret, ts, self.method.as_str(), &full, &bytes);
        let mut b = Request::builder()
            .method(self.method)
            .uri(&full)
            .header("x-internal-timestamp", ts.to_string())
            .header("x-internal-signature", sig)
            .header("content-type", "application/json");
        if let Some(t) = self.token {
            b = b.header("x-delegation-token", t);
        }
        if let Some(c) = self.company_header {
            b = b.header("x-company-id", c.to_string());
        }
        send(router, b.body(Body::from(bytes)).unwrap()).await
    }
}

#[derive(Default)]
struct Stub {
    /// Bodies the core sent to /assistant/chat.
    asked: Vec<Value>,
    fail: bool,
}

async fn start_stub(stub: Arc<Mutex<Stub>>) -> String {
    let chat = {
        let stub = stub.clone();
        move |Json(body): Json<Value>| {
            let stub = stub.clone();
            async move {
                let mut s = stub.lock().unwrap();
                s.asked.push(body);
                if s.fail {
                    return Err(StatusCode::INTERNAL_SERVER_ERROR);
                }
                Ok(Json(json!({
                    "reply": "You have **1 open lead**.",
                    "artifacts": [{ "kind": "metric", "title": "Leads", "spec": { "source": "leads" }, "result": { "total": "1" } }],
                    "tools": [{ "name": "query_metrics", "ok": true }, { "name": "query_metrics", "ok": false }],
                    "outcome": "complete",
                    "usage": { "input_tokens": 1200, "output_tokens": 80 }
                })))
            }
        }
    };
    let app = Router::new()
        .route("/internal/v1/assistant/chat", post(chat))
        .route("/internal/v1/assistant/status", post(|| async { Json(json!({ "available": true })) }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

struct Person {
    token: String,
    cookie: String,
    user: Uuid,
}

async fn join(app: &TestApp, r: &Router, owner: &str, co: Uuid, template: &str) -> Person {
    let (email, token, cookie) = app.signup(PW).await;
    let roles = call(app, r, Method::GET, "/api/v1/roles", owner, co, None).await;
    let role = roles.body.as_array().unwrap().iter().find(|x| x["template_key"] == template).unwrap()["id"].clone();
    let res =
        call(app, r, Method::POST, "/api/v1/invitations", owner, co, Some(json!({ "email": email, "role_id": role })))
            .await;
    assert_eq!(res.status, StatusCode::CREATED, "{:?}", res.body);
    let link = {
        let outbox = app.outbox.lock().unwrap();
        let mail = outbox.iter().rev().find(|m| m.to == email).unwrap();
        mail.body.split("token=").nth(1).unwrap().split_whitespace().next().unwrap().to_owned()
    };
    let res = app.post("/api/v1/invitations/accept", json!({ "token": link }), Some(&token)).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    let user = sqlx::query_scalar("SELECT id FROM users WHERE email = $1")
        .bind(email.to_lowercase())
        .fetch_one(&app.db.owner)
        .await
        .unwrap();
    Person { token, cookie, user }
}

async fn company(app: &TestApp, token: &str, name: &str) -> Uuid {
    let r = app.post("/api/v1/companies", json!({ "name": name }), Some(token)).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    r.body["id"].as_str().unwrap().parse().unwrap()
}

async fn lead(app: &TestApp, r: &Router, token: &str, co: Uuid, name: &str) -> String {
    let res = call(app, r, Method::POST, "/api/v1/leads", token, co, Some(json!({ "full_name": name }))).await;
    assert_eq!(res.status, StatusCode::CREATED, "{:?}", res.body);
    res.body["id"].as_str().unwrap().to_owned()
}

fn names(res: &Res) -> Vec<String> {
    let mut v: Vec<String> =
        res.body["data"].as_array().unwrap().iter().map(|l| l["full_name"].as_str().unwrap().to_owned()).collect();
    v.sort();
    v
}

#[tokio::test]
async fn the_assistant_reads_only_what_the_user_can_see() {
    let _ = tracing_subscriber::fmt().with_test_writer().try_init();
    let Some(app) = common::app().await else { return };
    let stub = Arc::new(Mutex::new(Stub::default()));
    let url = start_stub(stub.clone()).await;
    let mut config = (*app.state.config).clone();
    config.intelligence = Some(IntelligenceConfig { url, secret: SECRET.to_vec() });
    let state = AppState { config: Arc::new(config), ..app.state.clone() };
    let r = router(state);

    let (_, owner, _) = app.signup(PW).await;
    let co = company(&app, &owner, "Shree Ayurveda").await;
    let other_co = company(&app, &owner, "Tulsi Traders").await;
    let emp = join(&app, &r, &owner, co, "employee").await;
    lead(&app, &r, &owner, co, "Joshi Clinic").await;
    lead(&app, &r, &owner, co, "Kerala Herbs").await;
    lead(&app, &r, &emp.token, co, "Rao Wellness").await;
    let foreign = lead(&app, &r, &owner, other_co, "Tulsi Pharmacy").await;

    // --- Asking: the core hands the service a token for this user only. ---
    let res = call(
        &app,
        &r,
        Method::POST,
        "/api/v1/assistant/messages",
        &emp.token,
        co,
        Some(json!({ "text": "How many leads do I have?\nThanks" })),
    )
    .await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(res.body["conversation"]["title"], "How many leads do I have?");
    assert_eq!(res.body["answer"]["content"], "You have **1 open lead**.");
    assert_eq!(res.body["answer"]["outcome"], "complete");
    assert_eq!(res.body["answer"]["artifacts"][0]["kind"], "metric");
    let conv = res.body["conversation"]["id"].as_str().unwrap().to_owned();
    let asked = stub.lock().unwrap().asked.last().unwrap().clone();
    let token = asked["delegation_token"].as_str().unwrap().to_owned();
    assert_eq!(asked["context"]["currency"], "INR");
    assert_eq!(asked["context"]["locale"], "en");
    assert_eq!(asked["messages"], json!([{ "role": "user", "content": "How many leads do I have?\nThanks" }]));
    assert!(asked.get("permissions").is_none(), "the service is never told what to allow; the core decides");

    // --- With that token: exactly the employee's view. ---
    let mine = Delegated::get("leads?status=all", &token).send(&r).await;
    assert_eq!(mine.status, StatusCode::OK, "{:?}", mine.body);
    assert_eq!(names(&mine), ["Rao Wellness"], "own scope, not the owner's leads");
    let owners = call(&app, &r, Method::GET, "/api/v1/leads?status=all", &owner, co, None).await;
    assert_eq!(names(&owners).len(), 3);
    let q = Delegated::post("analytics/query", &token, json!({ "source": "leads", "range": { "preset": "all_time" } }))
        .send(&r)
        .await;
    assert_eq!(q.status, StatusCode::OK, "{:?}", q.body);
    assert_eq!(q.body["total"], "1");
    let leave = Delegated::post("analytics/query", &token, json!({ "source": "leave" })).send(&r).await;
    assert_eq!(leave.status, StatusCode::FORBIDDEN, "employees cannot analyse leave, so neither can their assistant");

    // --- Nothing beyond reads, and never pay, sessions or exports. ---
    let write = Delegated::post("leads", &token, json!({ "full_name": "Injected" })).send(&r).await;
    assert_eq!(write.status, StatusCode::FORBIDDEN);
    let export =
        Delegated::post("analytics/export", &token, json!({ "spec": { "source": "leads" }, "what": "records" }))
            .send(&r)
            .await;
    assert_eq!(export.status, StatusCode::FORBIDDEN);
    let path = format!("employees/{}/compensation", emp.user);
    assert_eq!(Delegated::get(&path, &token).send(&r).await.status, StatusCode::FORBIDDEN);
    assert_eq!(Delegated::get("me/sessions", &token).send(&r).await.status, StatusCode::FORBIDDEN);
    assert_eq!(Delegated::get("leads/../me/sessions", &token).send(&r).await.status, StatusCode::FORBIDDEN);
    assert_eq!(Delegated::get("audit-logs", &token).send(&r).await.status, StatusCode::FORBIDDEN);
    let delete = Delegated { method: Method::DELETE, ..Delegated::get("leads", &token) };
    assert_eq!(delete.send(&r).await.status, StatusCode::FORBIDDEN);
    let still: i64 = sqlx::query_scalar("SELECT count(*) FROM leads WHERE company_id = $1 AND full_name = 'Injected'")
        .bind(co)
        .fetch_one(&app.db.owner)
        .await
        .unwrap();
    assert_eq!(still, 0);

    // --- The company comes from the token, never from a header. ---
    let swapped = Delegated { company_header: Some(other_co), ..Delegated::get("leads?status=all", &token) };
    let swapped = swapped.send(&r).await;
    assert_eq!(names(&swapped), ["Rao Wellness"]);
    let path = format!("leads/{foreign}");
    assert_eq!(Delegated::get(&path, &token).send(&r).await.status, StatusCode::NOT_FOUND);
    // A token the employee holds for another company they are not in: 403.
    let emp_sid: Uuid =
        sqlx::query_scalar("SELECT id FROM sessions WHERE user_id = $1 ORDER BY created_at DESC LIMIT 1")
            .bind(emp.user)
            .fetch_one(&app.db.owner)
            .await
            .unwrap();
    let jwt_secret = app.state.config.auth.jwt_secret.clone();
    let elsewhere = jwt::issue_delegation(&jwt_secret, emp.user, emp_sid, other_co, 60);
    assert_eq!(Delegated::get("leads", &elsewhere).send(&r).await.status, StatusCode::FORBIDDEN);

    // --- Forged, stale, missing or wrong-kind credentials: 401. ---
    let bad_sig =
        Delegated { secret: b"not-the-shared-secret-not-the-shared-secret", ..Delegated::get("leads", &token) };
    assert_eq!(bad_sig.send(&r).await.status, StatusCode::UNAUTHORIZED);
    let stale = Delegated { ts_offset: -1000, ..Delegated::get("leads", &token) };
    assert_eq!(stale.send(&r).await.status, StatusCode::UNAUTHORIZED);
    let none = Delegated { token: None, ..Delegated::get("leads", &token) };
    assert_eq!(none.send(&r).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        Delegated::get("leads", &emp.token).send(&r).await.status,
        StatusCode::UNAUTHORIZED,
        "an access token is not a delegation"
    );
    let expired = jwt::issue_delegation(&jwt_secret, emp.user, emp_sid, co, -120);
    assert_eq!(Delegated::get("leads", &expired).send(&r).await.status, StatusCode::UNAUTHORIZED);
    let forged = jwt::issue_delegation(b"some-other-jwt-secret-some-other-jwt-secret", emp.user, emp_sid, co, 60);
    assert_eq!(Delegated::get("leads", &forged).send(&r).await.status, StatusCode::UNAUTHORIZED);
    // The signature covers the query: changing it after signing fails.
    let full = "/internal/v1/delegated/leads?status=all";
    let ts = chrono::Utc::now().timestamp();
    let sig = internal_auth::sign(SECRET, ts, "GET", "/internal/v1/delegated/leads?status=open", b"");
    let tampered = Request::builder()
        .uri(full)
        .header("x-internal-timestamp", ts.to_string())
        .header("x-internal-signature", sig)
        .header("x-delegation-token", &token)
        .body(Body::empty())
        .unwrap();
    assert_eq!(send(&r, tampered).await.status, StatusCode::UNAUTHORIZED);
    // Without the service configured, the route does not exist at all.
    let plain = Delegated::get("leads", &token).send(&app.router).await;
    assert_eq!(plain.status, StatusCode::NOT_FOUND);

    // --- Conversations are private, even from the company owner. ---
    let got =
        call(&app, &r, Method::GET, &format!("/api/v1/assistant/conversations/{conv}"), &emp.token, co, None).await;
    assert_eq!(got.body["messages"].as_array().unwrap().len(), 2);
    assert_eq!(got.body["messages"][1]["tools"][1]["ok"], false);
    let peek = call(&app, &r, Method::GET, &format!("/api/v1/assistant/conversations/{conv}"), &owner, co, None).await;
    assert_eq!(peek.status, StatusCode::NOT_FOUND);
    let list = call(&app, &r, Method::GET, "/api/v1/assistant/conversations", &owner, co, None).await;
    assert_eq!(list.body, json!([]));
    let follow = json!({ "conversation_id": conv, "text": "And last month?", "locale": "gu" });
    let hijack = call(&app, &r, Method::POST, "/api/v1/assistant/messages", &owner, co, Some(follow.clone())).await;
    assert_eq!(hijack.status, StatusCode::NOT_FOUND);

    // --- A follow-up carries the history; a failed answer is recorded. ---
    stub.lock().unwrap().fail = true;
    let res = call(&app, &r, Method::POST, "/api/v1/assistant/messages", &emp.token, co, Some(follow)).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(res.body["answer"]["outcome"], "failed");
    let asked = stub.lock().unwrap().asked.last().unwrap().clone();
    assert_eq!(asked["messages"].as_array().unwrap().len(), 3);
    assert_eq!(asked["context"]["locale"], "gu");

    // The audit trail says what was looked up, never what was asked.
    let audit: Vec<Value> = sqlx::query_scalar(
        "SELECT changes FROM audit_logs WHERE company_id = $1 AND action = 'assistant.asked' ORDER BY occurred_at",
    )
    .bind(co)
    .fetch_all(&app.db.owner)
    .await
    .unwrap();
    assert_eq!(audit.len(), 2);
    assert_eq!(audit[0]["outcome"], "complete");
    assert!(!audit.iter().any(|a| a.to_string().contains("leads do I have")));

    // --- Validation, status, rename and delete. ---
    let empty =
        call(&app, &r, Method::POST, "/api/v1/assistant/messages", &emp.token, co, Some(json!({ "text": "  " }))).await;
    assert_eq!(empty.status, StatusCode::UNPROCESSABLE_ENTITY);
    let fr = call(
        &app,
        &r,
        Method::POST,
        "/api/v1/assistant/messages",
        &emp.token,
        co,
        Some(json!({ "text": "Hi", "locale": "fr" })),
    )
    .await;
    assert_eq!(fr.status, StatusCode::UNPROCESSABLE_ENTITY);
    let status = call(&app, &r, Method::GET, "/api/v1/assistant/status", &emp.token, co, None).await;
    assert_eq!(status.body, json!({ "available": true }));
    let off = call(&app, &app.router, Method::GET, "/api/v1/assistant/status", &emp.token, co, None).await;
    assert_eq!(off.body, json!({ "available": false }));
    let off = call(
        &app,
        &app.router,
        Method::POST,
        "/api/v1/assistant/messages",
        &emp.token,
        co,
        Some(json!({ "text": "Hi" })),
    )
    .await;
    assert_eq!(off.status, StatusCode::SERVICE_UNAVAILABLE);
    let renamed = call(
        &app,
        &r,
        Method::PATCH,
        &format!("/api/v1/assistant/conversations/{conv}"),
        &emp.token,
        co,
        Some(json!({ "title": "Lead count" })),
    )
    .await;
    assert_eq!(renamed.body["title"], "Lead count");
    let gone =
        call(&app, &r, Method::DELETE, &format!("/api/v1/assistant/conversations/{conv}"), &emp.token, co, None).await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT);
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM assistant_messages WHERE conversation_id = $1::uuid")
        .bind(&conv)
        .fetch_one(&app.db.owner)
        .await
        .unwrap();
    assert_eq!(left, 0, "deleting a conversation removes the questions themselves");

    // --- Signing out ends the assistant's access immediately. ---
    let res = app
        .call(
            Method::POST,
            "/api/v1/auth/logout",
            None,
            Req { cookie: Some(&emp.cookie), csrf: true, ..Default::default() },
        )
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    assert_eq!(Delegated::get("leads", &token).send(&r).await.status, StatusCode::UNAUTHORIZED);
}
