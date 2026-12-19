//! Phase 11b: API keys, signed webhooks, SMS / WhatsApp providers, and
//! CSV / Excel import and export.

mod common;

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    Router,
    body::{Body, Bytes},
    http::{HeaderMap, Method, Request, StatusCode, header},
};
use common::{Req, Res, TestApp};
use hmac::{Hmac, Mac};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sha2::Sha256;
use tower::ServiceExt;
use uuid::Uuid;

const PW: &str = "Saffron-Ledger-24";

async fn call(
    app: &TestApp,
    method: Method,
    uri: &str,
    token: &str,
    company: Option<Uuid>,
    body: Option<Value>,
) -> Res {
    app.call(method, uri, body, Req { bearer: Some(token), company, ..Default::default() }).await
}

async fn get(app: &TestApp, uri: &str, token: &str, company: Uuid) -> Res {
    call(app, Method::GET, uri, token, Some(company), None).await
}

async fn post(app: &TestApp, uri: &str, token: &str, company: Uuid, body: Value) -> Res {
    call(app, Method::POST, uri, token, Some(company), Some(body)).await
}

async fn raw(
    app: &TestApp,
    uri: &str,
    token: &str,
    company: Uuid,
    name: &str,
    bytes: &[u8],
) -> (StatusCode, Value, String) {
    let req = Request::builder()
        .method(Method::POST)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-company-id", company.to_string())
        .header("x-file-name", name)
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .body(Body::from(bytes.to_vec()))
        .unwrap();
    let res = app.router.clone().oneshot(req).await.unwrap();
    let (parts, body) = res.into_parts();
    let bytes = body.collect().await.unwrap().to_bytes();
    (parts.status, serde_json::from_slice(&bytes).unwrap_or(Value::Null), String::from_utf8_lossy(&bytes).into_owned())
}

async fn text(app: &TestApp, uri: &str, token: &str, company: Uuid) -> (StatusCode, String) {
    let req = Request::builder()
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-company-id", company.to_string())
        .body(Body::empty())
        .unwrap();
    let res = app.router.clone().oneshot(req).await.unwrap();
    let status = res.status();
    (status, String::from_utf8_lossy(&res.into_body().collect().await.unwrap().to_bytes()).into_owned())
}

async fn role_id(app: &TestApp, token: &str, company: Uuid, template: &str) -> String {
    let r = get(app, "/api/v1/roles", token, company).await;
    r.body.as_array().unwrap().iter().find(|r| r["template_key"] == template).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

struct Person {
    token: String,
    user: String,
}

async fn join(app: &TestApp, owner: &str, company: Uuid, template: &str) -> Person {
    let (email, token, _) = app.signup(PW).await;
    let body = json!({ "email": email, "role_id": role_id(app, owner, company, template).await });
    let r = post(app, "/api/v1/invitations", owner, company, body).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let link = {
        let outbox = app.outbox.lock().unwrap();
        let mail = outbox.iter().rev().find(|m| m.to == email).unwrap();
        mail.body.split("token=").nth(1).unwrap().split_whitespace().next().unwrap().to_owned()
    };
    let r = app.post("/api/v1/invitations/accept", json!({ "token": link }), Some(&token)).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let me = app.get("/api/v1/me", &token).await;
    Person { token, user: me.body["user"]["id"].as_str().unwrap().to_owned() }
}

async fn company(app: &TestApp, token: &str, name: &str) -> Uuid {
    let r = app.post("/api/v1/companies", json!({ "name": name }), Some(token)).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    r.body["id"].as_str().unwrap().parse().unwrap()
}

type Seen = Arc<Mutex<Vec<(String, HeaderMap, Bytes)>>>;

/// A local HTTP endpoint recording every POST; answers `status`.
async fn receiver(status: StatusCode, answer: Value) -> (String, Seen) {
    let seen: Seen = Arc::new(Mutex::new(Vec::new()));
    let s2 = seen.clone();
    let app = Router::new().fallback(move |uri: axum::http::Uri, headers: HeaderMap, body: Bytes| {
        let seen = s2.clone();
        let answer = answer.clone();
        async move {
            seen.lock().unwrap().push((uri.to_string(), headers, body));
            (status, axum::Json(answer))
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}"), seen)
}

#[tokio::test]
async fn api_keys_act_as_their_owner_in_one_company() {
    let Some(app) = common::app().await else { return };
    let (_, owner, _) = app.signup(PW).await;
    let co = company(&app, &owner, "Shree Ayurveda Keys").await;
    let other = company(&app, &owner, "Other Co Keys").await;
    let lead = post(&app, "/api/v1/leads", &owner, co, json!({ "full_name": "Asha Vaidya" })).await;
    assert_eq!(lead.status, StatusCode::CREATED);

    // Read-only key, shown once.
    let r = post(&app, "/api/v1/api-keys", &owner, co, json!({ "name": "Reporting", "expires_in_days": 30 })).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let key = r.body["token"].as_str().unwrap().to_owned();
    let key_id = r.body["key"]["id"].as_str().unwrap().to_owned();
    assert!(key.starts_with("crm_"));
    assert_eq!(r.body["key"]["read_only"], true);
    let stored: String = sqlx::query_scalar("SELECT secret_hash FROM api_keys WHERE id = $1::uuid")
        .bind(&key_id)
        .fetch_one(&app.db.owner)
        .await
        .unwrap();
    assert!(!key.contains(&stored) && stored.len() == 64, "only a hash is stored");
    let list = get(&app, "/api/v1/api-keys", &owner, co).await;
    assert!(list.body.to_string().find(&key[20..]).is_none(), "the secret is never listed");

    // Works without X-Company-Id; reads company data.
    let r = call(&app, Method::GET, "/api/v1/leads", &key, None, None).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["total"], 1);
    // Read-only, company-bound, and no account or key management.
    let r = call(&app, Method::POST, "/api/v1/leads", &key, None, Some(json!({ "full_name": "X" }))).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = call(&app, Method::GET, "/api/v1/leads", &key, Some(other), None).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = call(&app, Method::GET, "/api/v1/me", &key, None, None).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = call(&app, Method::GET, "/api/v1/api-keys", &key, None, None).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = call(&app, Method::GET, "/api/v1/leads", &format!("{}x", &key[..key.len() - 1]), None, None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);

    // A read-write key can create, and the audit log names the key.
    let r = post(&app, "/api/v1/api-keys", &owner, co, json!({ "name": "Website form", "read_only": false })).await;
    let rw = r.body["token"].as_str().unwrap().to_owned();
    let r = call(&app, Method::POST, "/api/v1/leads", &rw, None, Some(json!({ "full_name": "Web Lead" }))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let via: Option<String> = sqlx::query_scalar(
        "SELECT changes->>'via_api_key' FROM audit_logs WHERE action = 'crm.lead.created' AND resource_id = $1::uuid",
    )
    .bind(r.body["id"].as_str().unwrap())
    .fetch_one(&app.db.owner)
    .await
    .unwrap();
    assert!(via.is_some());

    // Employees cannot create keys; owners see and revoke everyone's.
    let emp = join(&app, &owner, co, "employee").await;
    let r = post(&app, "/api/v1/api-keys", &emp.token, co, json!({ "name": "Mine" })).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let mgr = join(&app, &owner, co, "manager").await;
    let r = post(&app, "/api/v1/api-keys", &mgr.token, co, json!({ "name": "Manager key" })).await;
    assert_eq!(r.status, StatusCode::CREATED);
    let mgr_key = r.body["token"].as_str().unwrap().to_owned();
    let mgr_key_id = r.body["key"]["id"].as_str().unwrap().to_owned();
    let r = get(&app, "/api/v1/api-keys?all=true", &mgr.token, co).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = get(&app, "/api/v1/api-keys?all=true", &owner, co).await;
    assert_eq!(r.body["items"].as_array().unwrap().len(), 3);
    let r = post(&app, &format!("/api/v1/api-keys/{mgr_key_id}/revoke"), &owner, co, json!({})).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["status"], "revoked");
    let r = call(&app, Method::GET, "/api/v1/leads", &mgr_key, None, None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);

    // Expired keys stop working.
    sqlx::query("UPDATE api_keys SET expires_at = now() - interval '1 second' WHERE id = $1::uuid")
        .bind(&key_id)
        .execute(&app.db.owner)
        .await
        .unwrap();
    let r = call(&app, Method::GET, "/api/v1/leads", &key, None, None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    let _ = emp.user;
}

fn verify(secret: &str, headers: &HeaderMap, body: &[u8]) -> bool {
    let sig = headers.get("x-ledger-signature").unwrap().to_str().unwrap();
    let (t, v1) = sig.split_once(",v1=").unwrap();
    let t = t.strip_prefix("t=").unwrap();
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(format!("{t}.").as_bytes());
    mac.update(body);
    mac.verify_slice(&hex::decode(v1).unwrap()).is_ok()
}

async fn delivery_status(app: &TestApp, webhook: &str) -> Vec<(String, String, i32)> {
    sqlx::query_as(
        "SELECT event, status, attempts FROM webhook_deliveries WHERE webhook_id = $1::uuid ORDER BY created_at",
    )
    .bind(webhook)
    .fetch_all(&app.db.owner)
    .await
    .unwrap()
}

/// Run the webhook worker until nothing for this endpoint is waiting.
async fn drain(app: &TestApp, webhook: &str) {
    for _ in 0..50 {
        crm_api::integrations::webhooks::deliver(&app.state).await.unwrap();
        let due: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM webhook_deliveries WHERE webhook_id = $1::uuid
                             AND (status = 'sending' OR (status = 'pending' AND next_attempt_at <= now())))",
        )
        .bind(webhook)
        .fetch_one(&app.db.owner)
        .await
        .unwrap();
        if !due {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[tokio::test]
async fn webhooks_are_signed_retried_and_admin_only() {
    let Some(app) = common::app().await else { return };
    let (_, owner, _) = app.signup(PW).await;
    let co = company(&app, &owner, "Shree Ayurveda Hooks").await;
    let (base, seen) = receiver(StatusCode::OK, json!({ "ok": true })).await;

    let bad = post(
        &app,
        "/api/v1/webhooks",
        &owner,
        co,
        json!({ "name": "x", "url": "ftp://x", "events": ["lead.created"] }),
    )
    .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
    let bad =
        post(&app, "/api/v1/webhooks", &owner, co, json!({ "name": "x", "url": base, "events": ["lead.exploded"] }))
            .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);

    let r = post(
        &app,
        "/api/v1/webhooks",
        &owner,
        co,
        json!({ "name": "Accounting", "url": format!("{base}/hooks/crm"), "events": ["lead.created", "lead.status_changed"] }),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let hook = r.body["webhook"]["id"].as_str().unwrap().to_owned();
    let secret = r.body["secret"].as_str().unwrap().to_owned();
    assert!(secret.starts_with("whsec_"));
    let list = get(&app, "/api/v1/webhooks", &owner, co).await;
    assert!(!list.body.to_string().contains(&secret), "the secret is shown once only");

    // An event queues a delivery in the same transaction; the worker signs and sends it.
    let lead =
        post(&app, "/api/v1/leads", &owner, co, json!({ "full_name": "Asha Vaidya", "email": "asha@vaidya.in" })).await;
    let lead_id = lead.body["id"].as_str().unwrap().to_owned();
    post(&app, "/api/v1/customers", &owner, co, json!({ "kind": "business", "display_name": "Not subscribed" })).await;
    assert_eq!(delivery_status(&app, &hook).await.len(), 1);
    drain(&app, &hook).await;
    {
        let got = seen.lock().unwrap();
        assert_eq!(got.len(), 1);
        let (path, headers, body) = &got[0];
        assert_eq!(path, "/hooks/crm");
        assert_eq!(headers["x-ledger-event"], "lead.created");
        assert!(verify(&secret, headers, body), "valid signature");
        assert!(!verify("whsec_wrong", headers, body));
        let payload: Value = serde_json::from_slice(body).unwrap();
        assert_eq!(payload["event"], "lead.created");
        assert_eq!(payload["record_id"], lead_id.as_str());
        assert_eq!(payload["data"]["email"], "asha@vaidya.in");
        assert_eq!(payload["company_id"], co.to_string());
    }
    assert_eq!(delivery_status(&app, &hook).await[0].1, "succeeded");

    // Rotating the secret signs later deliveries with the new one.
    let rot = post(&app, &format!("/api/v1/webhooks/{hook}/rotate-secret"), &owner, co, json!({})).await;
    let secret2 = rot.body["secret"].as_str().unwrap().to_owned();
    let r = post(&app, &format!("/api/v1/webhooks/{hook}/test"), &owner, co, json!({})).await;
    assert_eq!(r.status, StatusCode::ACCEPTED);
    drain(&app, &hook).await;
    {
        let got = seen.lock().unwrap();
        let (_, headers, body) = got.last().unwrap();
        assert_eq!(headers["x-ledger-event"], "test.ping");
        assert!(verify(&secret2, headers, body) && !verify(&secret, headers, body));
    }

    // A failing endpoint is retried later, not dropped.
    let (bad_base, bad_seen) = receiver(StatusCode::INTERNAL_SERVER_ERROR, json!({})).await;
    let r = call(
        &app,
        Method::PATCH,
        &format!("/api/v1/webhooks/{hook}"),
        &owner,
        Some(co),
        Some(json!({ "url": format!("{bad_base}/down") })),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let r = call(
        &app,
        Method::PATCH,
        &format!("/api/v1/leads/{lead_id}"),
        &owner,
        Some(co),
        Some(json!({ "status": "contacted", "version": lead.body["version"] })),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    drain(&app, &hook).await;
    let all = delivery_status(&app, &hook).await;
    let last = all.iter().find(|d| d.0 == "lead.status_changed").unwrap();
    assert_eq!((last.1.as_str(), last.2), ("pending", 1), "retried later");
    assert_eq!(bad_seen.lock().unwrap().len(), 1);
    let detail = get(&app, &format!("/api/v1/webhooks/{hook}?status=pending"), &owner, co).await;
    assert_eq!(detail.body["deliveries"][0]["last_status_code"], 500);

    // After the last attempt it fails; ten failures in a row switch the endpoint off.
    sqlx::query("UPDATE webhook_deliveries SET attempts = 6, next_attempt_at = now() WHERE webhook_id = $1::uuid AND status = 'pending'")
        .bind(&hook)
        .execute(&app.db.owner)
        .await
        .unwrap();
    sqlx::query("UPDATE webhooks SET failure_streak = 9 WHERE id = $1::uuid")
        .bind(&hook)
        .execute(&app.db.owner)
        .await
        .unwrap();
    drain(&app, &hook).await;
    let w = get(&app, &format!("/api/v1/webhooks/{hook}"), &owner, co).await;
    assert_eq!(w.body["webhook"]["is_active"], false);
    assert!(w.body["webhook"]["disabled_reason"].as_str().unwrap().contains("10"));
    post(&app, "/api/v1/leads", &owner, co, json!({ "full_name": "While off" })).await;
    assert!(!delivery_status(&app, &hook).await.iter().any(|d| d.1 == "pending"), "nothing queued while off");

    // Only admins manage webhooks; API keys never do.
    let mgr = join(&app, &owner, co, "manager").await;
    assert_eq!(get(&app, "/api/v1/webhooks", &mgr.token, co).await.status, StatusCode::FORBIDDEN);
    let k = post(&app, "/api/v1/api-keys", &owner, co, json!({ "name": "k" })).await;
    let key = k.body["token"].as_str().unwrap();
    assert_eq!(call(&app, Method::GET, "/api/v1/webhooks", key, None, None).await.status, StatusCode::FORBIDDEN);
    let r = call(&app, Method::DELETE, &format!("/api/v1/webhooks/{hook}"), &owner, Some(co), None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    let _ = mgr.user;
}

#[tokio::test]
async fn messages_go_out_through_the_company_provider() {
    let Some(mut app) = common::app().await else { return };
    let (fake, seen) = receiver(StatusCode::CREATED, json!({ "sid": "SM0123456789" })).await;
    let mut cfg = (*app.state.config).clone();
    cfg.twilio_api_base = fake.clone();
    app.state.config = Arc::new(cfg);
    app.router = crm_api::router(app.state.clone());

    let (_, owner, _) = app.signup(PW).await;
    let co = company(&app, &owner, "Shree Ayurveda Messages").await;
    let lead =
        post(&app, "/api/v1/leads", &owner, co, json!({ "full_name": "Asha Vaidya", "phone": "+91 98765 43210" }))
            .await;
    let lead_id = lead.body["id"].as_str().unwrap().to_owned();

    // Nothing connected yet.
    let t = get(&app, &format!("/api/v1/messages?record_type=lead&record_id={lead_id}"), &owner, co).await;
    assert_eq!(t.body["channels"], json!([]));
    assert_eq!(t.body["suggested_to"], "+919876543210");
    let send = json!({ "record_type": "lead", "record_id": lead_id, "channel": "sms", "to": "+919876543210", "body": "Namaste" });
    assert_eq!(post(&app, "/api/v1/messages", &owner, co, send.clone()).await.status, StatusCode::CONFLICT);

    let sid = format!("AC{}", "0a".repeat(16));
    let save = |secret: Option<&str>| {
        json!({ "provider": "twilio", "label": "Twilio SMS", "settings": { "account_sid": sid, "from": "+14155550123" },
                "secret": secret })
    };
    let r = call(&app, Method::PUT, "/api/v1/messaging/providers/sms", &owner, Some(co), Some(save(None))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "a token is needed to connect");
    let r = call(
        &app,
        Method::PUT,
        "/api/v1/messaging/providers/sms",
        &owner,
        Some(co),
        Some(save(Some("tw-secret-token-0123456789"))),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert!(!r.body.to_string().contains("tw-secret"), "tokens are never returned");
    let stored: Vec<u8> = sqlx::query_scalar("SELECT secret_enc FROM messaging_providers WHERE company_id = $1")
        .bind(co)
        .fetch_one(&app.db.owner)
        .await
        .unwrap();
    assert!(!String::from_utf8_lossy(&stored).contains("tw-secret"), "stored encrypted");

    // Test message goes straight to the provider.
    let r = post(&app, "/api/v1/messaging/providers/sms/test", &owner, co, json!({ "to": "+91 90000 00001" })).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["ok"], true);
    {
        let got = seen.lock().unwrap();
        let (path, headers, body) = got.last().unwrap();
        assert_eq!(path, &format!("/2010-04-01/Accounts/{sid}/Messages.json"));
        let auth = headers[header::AUTHORIZATION].to_str().unwrap();
        assert!(auth.starts_with("Basic "));
        let form = String::from_utf8_lossy(body);
        assert!(form.contains("To=%2B919000000001") && form.contains("From=%2B14155550123"), "{form}");
    }

    // A message to a lead is queued, logged on the timeline and sent by the worker.
    let r = post(&app, "/api/v1/messages", &owner, co, send.clone()).await;
    assert_eq!(r.status, StatusCode::ACCEPTED, "{:?}", r.body);
    assert_eq!(r.body["status"], "queued");
    let mid = r.body["id"].as_str().unwrap().to_owned();
    for _ in 0..30 {
        crm_api::integrations::messaging::deliver(&app.state).await.unwrap();
        let s: String = sqlx::query_scalar("SELECT status FROM outbound_messages WHERE id = $1::uuid")
            .bind(&mid)
            .fetch_one(&app.db.owner)
            .await
            .unwrap();
        if s == "sent" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let t = get(&app, &format!("/api/v1/messages?record_type=lead&record_id={lead_id}"), &owner, co).await;
    assert_eq!(t.body["items"][0]["status"], "sent");
    assert_eq!(t.body["channels"], json!(["sms"]));
    let timeline = get(&app, &format!("/api/v1/crm/timeline?lead_id={lead_id}"), &owner, co).await;
    assert!(timeline.body.to_string().contains(r#""to":"+919876543210""#), "{:?}", timeline.body);

    // Employees may message only their own leads; and only admins configure.
    let emp = join(&app, &owner, co, "employee").await;
    assert_eq!(post(&app, "/api/v1/messages", &emp.token, co, send.clone()).await.status, StatusCode::NOT_FOUND);
    let own = post(&app, "/api/v1/leads", &emp.token, co, json!({ "full_name": "Emp Lead" })).await;
    let mut mine = send.clone();
    mine["record_id"] = own.body["id"].clone();
    assert_eq!(post(&app, "/api/v1/messages", &emp.token, co, mine).await.status, StatusCode::ACCEPTED);
    assert_eq!(get(&app, "/api/v1/messaging/providers", &emp.token, co).await.status, StatusCode::FORBIDDEN);
    let bad =
        json!({ "record_type": "lead", "record_id": lead_id, "channel": "sms", "to": "98765 43210", "body": "x" });
    assert_eq!(post(&app, "/api/v1/messages", &owner, co, bad).await.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Disconnecting fails what still waits; the log stays.
    let waiting = post(&app, "/api/v1/messages", &owner, co, send).await;
    let r = call(&app, Method::DELETE, "/api/v1/messaging/providers/sms", &owner, Some(co), None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    let s: String = sqlx::query_scalar("SELECT status FROM outbound_messages WHERE id = $1::uuid")
        .bind(waiting.body["id"].as_str().unwrap())
        .fetch_one(&app.db.owner)
        .await
        .unwrap();
    assert_eq!(s, "failed");
    let t = get(&app, &format!("/api/v1/messages?record_type=lead&record_id={lead_id}"), &owner, co).await;
    assert_eq!(t.body["items"].as_array().unwrap().len(), 2);
    let _ = emp.user;
}

#[tokio::test]
async fn imports_check_every_row_and_exports_respect_scope() {
    let Some(app) = common::app().await else { return };
    let (_, owner, _) = app.signup(PW).await;
    let co = company(&app, &owner, "Shree Ayurveda Imports").await;
    let existing = post(&app, "/api/v1/leads", &owner, co, json!({ "full_name": "Old", "email": "old@x.in" })).await;
    assert_eq!(existing.status, StatusCode::CREATED);
    let mgr = join(&app, &owner, co, "manager").await;

    let csv = "Name;E-mail;Mobile;Owner;Value\r\n\
               Asha Vaidya;asha@vaidya.in;+91 98765 43210;;12500\r\n\
               \"Shah, Priya\";old@x.in;;;\r\n\
               ;nobody@x.in;;;\r\n\
               Ravi;ravi@x.in;;ghost@nowhere.in;\r\n\
               Meena;meena@x.in;;;abc\r\n";
    let (s, parsed, _) = raw(&app, "/api/v1/imports/parse", &owner, co, "leads.csv", csv.as_bytes()).await;
    assert_eq!(s, StatusCode::OK, "{parsed:?}");
    assert_eq!(parsed["headers"], json!(["Name", "E-mail", "Mobile", "Owner", "Value"]));
    assert_eq!(parsed["rows"].as_array().unwrap().len(), 5);
    assert_eq!(parsed["rows"][1][0], "Shah, Priya");
    let (s, _, _) = raw(&app, "/api/v1/imports/parse", &owner, co, "x.bin", b"\x00\x01\x02binary").await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    let fields = get(&app, "/api/v1/imports/fields?entity=lead", &owner, co).await;
    assert!(fields.body.as_array().unwrap().iter().any(|f| f["key"] == "full_name" && f["required"] == true));
    let mapping = json!({ "0": "full_name", "1": "email", "2": "phone", "3": "owner_email", "4": "estimated_value" });
    let body = |dry: bool| json!({ "entity": "lead", "file_name": "leads.csv", "mapping": mapping, "rows": parsed["rows"], "dry_run": dry });
    let r =
        post(&app, "/api/v1/imports", &owner, co, json!({ "entity": "lead", "mapping": {}, "rows": [["a"]] })).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "the name must be mapped");

    let dry = post(&app, "/api/v1/imports", &owner, co, body(true)).await;
    assert_eq!(dry.status, StatusCode::OK, "{:?}", dry.body);
    assert_eq!(
        (dry.body["created"].as_u64(), dry.body["skipped"].as_u64(), dry.body["rejected"].as_u64()),
        (Some(1), Some(1), Some(3))
    );
    let problems = dry.body["problems"].to_string();
    assert!(problems.contains("ghost@nowhere.in is not a member"), "{problems}");
    assert!(problems.contains("full_name"), "{problems}");
    let count = || async { get(&app, "/api/v1/leads?status=all", &owner, co).await.body["total"].as_i64().unwrap() };
    assert_eq!(count().await, 1, "a dry run saves nothing");

    let run = post(&app, "/api/v1/imports", &owner, co, body(false)).await;
    assert_eq!(run.status, StatusCode::OK);
    assert_eq!(run.body["created"], 1);
    assert!(run.body["id"].is_string());
    assert_eq!(count().await, 2);
    let hist = get(&app, "/api/v1/imports", &owner, co).await;
    assert_eq!(hist.body[0]["rejected"], 3);
    // Duplicates can be created on purpose.
    let mut again = body(false);
    again["duplicates"] = json!("create");
    again["rows"] = json!([parsed["rows"][1]]);
    assert_eq!(post(&app, "/api/v1/imports", &owner, co, again).await.body["created"], 1);

    // Customers, with a type default.
    let rows = json!([["Vaidya Clinic", "", "Pune"], ["Asha Home", "individual", ""]]);
    let r = post(
        &app,
        "/api/v1/imports",
        &owner,
        co,
        json!({ "entity": "customer", "mapping": { "0": "display_name", "1": "kind", "2": "address.city" }, "rows": rows }),
    )
    .await;
    assert_eq!(r.body["created"], 2, "{:?}", r.body);

    // Export: the columns import straight back; the formula cell is defused.
    post(&app, "/api/v1/leads", &owner, co, json!({ "full_name": "=HYPERLINK(\"x\")" })).await;
    let (s, csv) = text(&app, "/api/v1/leads/export?status=all", &owner, co).await;
    assert_eq!(s, StatusCode::OK);
    assert!(csv.starts_with('\u{feff}'));
    assert!(csv.contains("\"Full name\",\"Company\""));
    assert!(csv.contains("\"Asha Vaidya\""));
    assert!(csv.contains("\"'=HYPERLINK(\"\"x\"\")\""));
    let (s, csv) = text(&app, "/api/v1/customers/export?status=all", &owner, co).await;
    assert_eq!(s, StatusCode::OK);
    assert!(csv.contains("\"Pune\""));
    let audited: i64 =
        sqlx::query_scalar("SELECT count(*) FROM audit_logs WHERE company_id = $1 AND action LIKE 'crm.%.exported'")
            .bind(co)
            .fetch_one(&app.db.owner)
            .await
            .unwrap();
    assert_eq!(audited, 2);

    // Managers export their branch (none here: rows outside it are left out); employees cannot export.
    let (s, csv) = text(&app, "/api/v1/leads/export?status=all", &mgr.token, co).await;
    assert_eq!(s, StatusCode::OK);
    assert!(!csv.contains("Asha Vaidya"), "only what both view and export scopes reach");
    let emp = join(&app, &owner, co, "employee").await;
    assert_eq!(text(&app, "/api/v1/leads/export", &emp.token, co).await.0, StatusCode::FORBIDDEN);
    assert_eq!(post(&app, "/api/v1/imports", &emp.token, co, body(true)).await.status, StatusCode::FORBIDDEN);
    let _ = (mgr.user, emp.user);
}

#[tokio::test]
async fn server_setup_status_is_for_admins_and_hides_secrets() {
    let Some(app) = common::app().await else { return };
    let (_, owner, _) = app.signup("Saffron-Ledger-24").await;
    let co = company(&app, &owner, "Setup Check Traders").await;
    let r = get(&app, "/api/v1/integrations/status", &owner, co).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let find = |list: &str, id: &str| r.body[list].as_array().unwrap().iter().find(|s| s["id"] == id).unwrap().clone();
    assert_eq!(find("server", "email")["configured"], false);
    assert_eq!(find("server", "google_sign_in")["configured"], false);
    assert_eq!(find("server", "ai")["configured"], false);
    assert_eq!(find("server", "storage")["configured"], true);
    assert_eq!(find("company", "sms")["configured"], false);
    assert_eq!(r.body["signup_open"], true);

    // With mail and Google configured, only the mail host shows.
    let mut cfg = (*app.state.config).clone();
    cfg.smtp_url = Some("smtps://me%40clinic.test:s3cret-pass@smtp.clinic.test:465".into());
    cfg.google = Some(crm_api::config::GoogleConfig {
        client_id: "id.apps.googleusercontent.com".into(),
        client_secret: "google-secret-value".into(),
        redirect_url: "http://localhost:8080/api/v1/auth/google/callback".into(),
        auth_url: "https://accounts.google.com/o/oauth2/v2/auth".into(),
        token_url: "https://oauth2.googleapis.com/token".into(),
    });
    let router = crm_api::router(crm_api::AppState { config: Arc::new(cfg), ..app.state.clone() });
    let req = Request::builder()
        .uri("/api/v1/integrations/status")
        .header(header::AUTHORIZATION, format!("Bearer {owner}"))
        .header("x-company-id", co.to_string())
        .body(Body::empty())
        .unwrap();
    let res = router.oneshot(req).await.unwrap();
    let text = String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    assert!(text.contains(r#""id":"email","configured":true,"detail":"smtp.clinic.test:465""#), "{text}");
    assert!(text.contains(r#""id":"google_sign_in","configured":true"#), "{text}");
    assert!(!text.contains("s3cret") && !text.contains("google-secret") && !text.contains("me%40clinic"), "{text}");

    // An employee cannot see it.
    let emp = join(&app, &owner, co, "employee").await;
    assert_eq!(get(&app, "/api/v1/integrations/status", &emp.token, co).await.status, StatusCode::FORBIDDEN);
}
