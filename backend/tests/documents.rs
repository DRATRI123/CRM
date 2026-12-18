//! Phase 11a: documents (versions, record access, file checks) and
//! notifications (inbox privacy, preferences, email outbox, expiry reminders).

mod common;

use axum::{
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use common::{Req, Res, TestApp};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use uuid::Uuid;

const PW: &str = "Saffron-Ledger-24";
const PDF: &[u8] = b"%PDF-1.7\n1 0 obj << /Type /Catalog >> endobj\ntrailer << >>\n%%EOF\n";
const PDF2: &[u8] = b"%PDF-1.7\n% second edition\n%%EOF\n";

async fn call(app: &TestApp, method: Method, uri: &str, token: &str, company: Uuid, body: Option<Value>) -> Res {
    app.call(method, uri, body, Req { bearer: Some(token), company: Some(company), ..Default::default() }).await
}

async fn get(app: &TestApp, uri: &str, token: &str, company: Uuid) -> Res {
    call(app, Method::GET, uri, token, company, None).await
}

async fn post(app: &TestApp, uri: &str, token: &str, company: Uuid, body: Value) -> Res {
    call(app, Method::POST, uri, token, company, Some(body)).await
}

/// Raw upload; returns status, JSON body and the raw bytes.
async fn raw(
    app: &TestApp,
    method: Method,
    uri: &str,
    token: &str,
    company: Uuid,
    name: Option<&str>,
    bytes: &[u8],
) -> (StatusCode, Value, Vec<u8>, axum::http::HeaderMap) {
    let mut b = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-company-id", company.to_string())
        .header(header::CONTENT_TYPE, "application/octet-stream");
    if let Some(n) = name {
        b = b.header("x-file-name", n);
    }
    let res = app.router.clone().oneshot(b.body(Body::from(bytes.to_vec())).unwrap()).await.unwrap();
    let (parts, body) = res.into_parts();
    let bytes = body.collect().await.unwrap().to_bytes().to_vec();
    let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (parts.status, json, bytes, parts.headers)
}

async fn upload(
    app: &TestApp,
    query: &str,
    token: &str,
    company: Uuid,
    name: &str,
    bytes: &[u8],
) -> (StatusCode, Value) {
    let (s, v, _, _) =
        raw(app, Method::POST, &format!("/api/v1/documents{query}"), token, company, Some(name), bytes).await;
    (s, v)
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
    membership: String,
    user: String,
    email: String,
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
    let access = get(app, "/api/v1/company/access", &token, company).await;
    let membership = access.body["membership_id"].as_str().unwrap().to_owned();
    let members = get(app, "/api/v1/members", owner, company).await;
    let user = members.body.as_array().unwrap().iter().find(|m| m["id"] == membership.as_str()).unwrap()["user_id"]
        .as_str()
        .unwrap()
        .to_owned();
    Person { token, membership, user, email }
}

async fn email_status(app: &TestApp, id: Uuid) -> String {
    sqlx::query_scalar("SELECT email_status FROM notifications WHERE id = $1")
        .bind(id)
        .fetch_one(&app.db.owner)
        .await
        .unwrap()
}

async fn company(app: &TestApp, token: &str, name: &str) -> Uuid {
    let r = app.post("/api/v1/companies", json!({ "name": name }), Some(token)).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    r.body["id"].as_str().unwrap().parse().unwrap()
}

#[tokio::test]
async fn documents_follow_the_records_they_belong_to() {
    let Some(app) = common::app().await else { return };
    let (_, owner, _) = app.signup(PW).await;
    let co = company(&app, &owner, "Shree Ayurveda").await;
    let other = company(&app, &owner, "Tulsi Traders").await;
    let a = join(&app, &owner, co, "employee").await;
    let b = join(&app, &owner, co, "employee").await;

    // A's own lead; B cannot see it, so cannot see or add its files.
    let lead = post(&app, "/api/v1/leads", &a.token, co, json!({ "full_name": "Asha Vaidya" })).await;
    assert_eq!(lead.status, StatusCode::CREATED, "{:?}", lead.body);
    let lead = lead.body["id"].as_str().unwrap().to_owned();
    let q = format!("?record_type=lead&record_id={lead}&category=Contracts");
    let (s, doc) = upload(&app, &q, &a.token, co, "Treatment%20plan.pdf", PDF).await;
    assert_eq!(s, StatusCode::CREATED, "{doc:?}");
    assert_eq!(doc["title"], "Treatment plan");
    assert_eq!(doc["version"], 1);
    assert_eq!(doc["content_type"], "application/pdf");
    assert_eq!(doc["record_label"], "Asha Vaidya");
    assert_eq!(doc["can_edit"], true);
    let id = doc["id"].as_str().unwrap().to_owned();

    assert_eq!(upload(&app, &q, &b.token, co, "x.pdf", PDF).await.0, StatusCode::NOT_FOUND);
    let listed = get(&app, &format!("/api/v1/documents?record_type=lead&record_id={lead}"), &b.token, co).await;
    assert_eq!(listed.status, StatusCode::NOT_FOUND);
    assert_eq!(get(&app, &format!("/api/v1/documents/{id}"), &b.token, co).await.status, StatusCode::NOT_FOUND);
    let (s, _, _, _) =
        raw(&app, Method::GET, &format!("/api/v1/documents/{id}/versions/1/content"), &b.token, co, None, b"").await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    // Another company's header changes nothing.
    assert_eq!(get(&app, &format!("/api/v1/documents/{id}"), &owner, other).await.status, StatusCode::NOT_FOUND);
    // The owner sees it (company scope).
    let listed = get(&app, &format!("/api/v1/documents?record_type=lead&record_id={lead}"), &owner, co).await;
    assert_eq!(listed.body["total"], 1, "{:?}", listed.body);

    // Files are judged by their bytes; names lose their paths.
    for (name, bytes) in
        [("x.svg", &b"<svg onload=alert(1)>"[..]), ("x.html", b"<html><script>"), ("run.exe", b"MZ\x90\x00")]
    {
        let (s, body) = upload(&app, &q, &a.token, co, name, bytes).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{name}: {body:?}");
    }
    assert_eq!(upload(&app, &q, &a.token, co, "empty.pdf", b"").await.0, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, _, _, _) = raw(&app, Method::POST, &format!("/api/v1/documents{q}"), &a.token, co, None, PDF).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, d) = upload(&app, "", &a.token, co, "..%2F..%2Fnotes.txt", "निदान नोट्स".as_bytes()).await;
    assert_eq!(s, StatusCode::CREATED, "{d:?}");
    assert_eq!(d["file_name"], "notes.txt");
    let bad =
        upload(&app, "?record_type=invoice&record_id=00000000-0000-0000-0000-000000000000", &a.token, co, "a.pdf", PDF)
            .await;
    assert_eq!(bad.0, StatusCode::UNPROCESSABLE_ENTITY);

    // Download, inline preview and a second version.
    let (s, _, bytes, h) =
        raw(&app, Method::GET, &format!("/api/v1/documents/{id}/versions/1/content"), &a.token, co, None, b"").await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(bytes, PDF);
    assert!(
        h[header::CONTENT_DISPOSITION].to_str().unwrap().starts_with("attachment; filename=\"Treatment plan.pdf\"")
    );
    assert!(h["content-security-policy"].to_str().unwrap().contains("sandbox"));
    let (_, _, _, h) = raw(
        &app,
        Method::GET,
        &format!("/api/v1/documents/{id}/versions/1/content?inline=true"),
        &a.token,
        co,
        None,
        b"",
    )
    .await;
    assert!(h[header::CONTENT_DISPOSITION].to_str().unwrap().starts_with("inline"));
    let (s, v2, _, _) = raw(
        &app,
        Method::POST,
        &format!("/api/v1/documents/{id}/versions?note=Signed"),
        &a.token,
        co,
        Some("plan-signed.pdf"),
        PDF2,
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{v2:?}");
    assert_eq!(v2["version"], 2);
    assert_eq!(v2["versions"].as_array().unwrap().len(), 2);
    assert_eq!(v2["versions"][0]["note"], "Signed");
    let (_, _, old, _) =
        raw(&app, Method::GET, &format!("/api/v1/documents/{id}/versions/1/content"), &a.token, co, None, b"").await;
    assert_eq!(old, PDF);

    // Library: everyone sees it; only the uploader (or broader edit rights) changes it.
    let today = chrono::Utc::now().date_naive();
    let soon = today + chrono::Duration::days(5);
    let (s, lib) =
        upload(&app, &format!("?category=Licences&expires_on={soon}"), &a.token, co, "Drug%20licence.pdf", PDF).await;
    assert_eq!(s, StatusCode::CREATED, "{lib:?}");
    let lib_id = lib["id"].as_str().unwrap().to_owned();
    let seen = get(&app, "/api/v1/documents?category=Licences", &b.token, co).await;
    assert_eq!(seen.body["total"], 1, "{:?}", seen.body);
    let r = call(
        &app,
        Method::PATCH,
        &format!("/api/v1/documents/{lib_id}"),
        &b.token,
        co,
        Some(json!({ "title": "Mine now" })),
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(
        call(&app, Method::DELETE, &format!("/api/v1/documents/{lib_id}"), &b.token, co, None).await.status,
        StatusCode::FORBIDDEN
    );
    let r = call(
        &app,
        Method::PATCH,
        &format!("/api/v1/documents/{lib_id}"),
        &a.token,
        co,
        Some(json!({ "description": "FDA Gujarat" })),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["description"], "FDA Gujarat");
    let expiring = get(&app, "/api/v1/documents?expiring=true", &owner, co).await;
    assert_eq!(expiring.body["total"], 1);
    let cats = get(&app, "/api/v1/documents/categories", &owner, co).await;
    assert_eq!(cats.body, json!(["Licences"]));

    // Employee files: the employee and HR (the owner), not colleagues; reads are audited.
    let eq = format!("?record_type=employee&record_id={}", a.membership);
    let (s, emp) = upload(&app, &eq, &owner, co, "Aadhaar.pdf", PDF).await;
    assert_eq!(s, StatusCode::CREATED, "{emp:?}");
    let emp_id = emp["id"].as_str().unwrap().to_owned();
    assert_eq!(get(&app, &format!("/api/v1/documents{eq}"), &a.token, co).await.body["total"], 1);
    assert_eq!(get(&app, &format!("/api/v1/documents{eq}"), &b.token, co).await.status, StatusCode::NOT_FOUND);
    let beq = format!("?record_type=employee&record_id={}", b.membership);
    assert_eq!(upload(&app, &beq, &a.token, co, "x.pdf", PDF).await.0, StatusCode::NOT_FOUND);
    let (s, _, _, _) =
        raw(&app, Method::GET, &format!("/api/v1/documents/{emp_id}/versions/1/content"), &a.token, co, None, b"")
            .await;
    assert_eq!(s, StatusCode::OK);
    let audit = get(&app, "/api/v1/audit-logs?action=document.downloaded", &owner, co).await;
    assert!(audit.body.to_string().contains(&emp_id), "{:?}", audit.body);

    // Expiry reminders: once per stage, in the app and by email. (Other
    // tests run workers on the same database, so the outcome is read from
    // the database rather than from this test's outbox.)
    crm_api::notify::run_once(&app.state).await.unwrap();
    let inbox = get(&app, "/api/v1/notifications", &a.token, co).await;
    let item = inbox.body["items"].as_array().unwrap().iter().find(|n| n["kind"] == "document.expiring").cloned();
    let item = item.unwrap_or_else(|| panic!("{:?}", inbox.body));
    assert!(item["title"].as_str().unwrap().contains("Drug licence"));
    assert_eq!(item["link"], format!("/documents/view?id={lib_id}"));
    let nid: Uuid = item["id"].as_str().unwrap().parse().unwrap();
    assert_eq!(email_status(&app, nid).await, "sent");
    crm_api::notify::run_once(&app.state).await.unwrap();
    let again = get(&app, "/api/v1/notifications", &a.token, co).await;
    let n = again.body["items"].as_array().unwrap().iter().filter(|n| n["kind"] == "document.expiring").count();
    assert_eq!(n, 1, "one reminder per stage");

    // Deleting removes every version from storage (via the worker).
    let before = app.state.storage.memory_keys().len();
    assert_eq!(
        call(&app, Method::DELETE, &format!("/api/v1/documents/{id}"), &owner, co, None).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(get(&app, &format!("/api/v1/documents/{id}"), &a.token, co).await.status, StatusCode::NOT_FOUND);
    crm_api::notify::run_once(&app.state).await.unwrap();
    assert_eq!(app.state.storage.memory_keys().len(), before - 2);
}

#[tokio::test]
async fn notifications_are_private_and_respect_choices() {
    let Some(app) = common::app().await else { return };
    let (_, owner, _) = app.signup(PW).await;
    let co = company(&app, &owner, "Shree Ayurveda").await;
    let a = join(&app, &owner, co, "employee").await;
    let b = join(&app, &owner, co, "employee").await;

    let t =
        post(&app, "/api/v1/tasks", &owner, co, json!({ "title": "Call Kerala Herbs", "assignee_user_id": a.user }))
            .await;
    assert_eq!(t.status, StatusCode::CREATED, "{:?}", t.body);
    let count = get(&app, "/api/v1/notifications/unread", &a.token, co).await;
    assert_eq!(count.body["unread"], 1);
    let inbox = get(&app, "/api/v1/notifications", &a.token, co).await;
    let n = &inbox.body["items"][0];
    assert_eq!(n["kind"], "task.assigned");
    assert_eq!(n["title"], "New task for you: Call Kerala Herbs");
    assert_eq!(n["actor_name"], "Test Person");
    let nid = n["id"].as_str().unwrap().to_owned();
    // Nobody else can see, read or dismiss it.
    assert_eq!(get(&app, "/api/v1/notifications", &b.token, co).await.body["items"], json!([]));
    assert_eq!(get(&app, "/api/v1/notifications", &owner, co).await.body["items"], json!([]));
    assert_eq!(
        post(&app, &format!("/api/v1/notifications/{nid}/read"), &b.token, co, json!({})).await.status,
        StatusCode::NOT_FOUND
    );
    // Email copy goes out through the worker.
    crm_api::notify::run_once(&app.state).await.unwrap();
    assert!(
        app.outbox
            .lock()
            .unwrap()
            .iter()
            .any(|m| m.to == a.email && m.subject == "[Shree Ayurveda] New task for you: Call Kerala Herbs")
    );
    let r = post(&app, &format!("/api/v1/notifications/{nid}/read"), &a.token, co, json!({})).await;
    assert_eq!(r.body["unread"], 0);

    // Self-assignment is not news.
    post(&app, "/api/v1/tasks", &a.token, co, json!({ "title": "My own task" })).await;
    assert_eq!(get(&app, "/api/v1/notifications/unread", &a.token, co).await.body["unread"], 0);

    // Choices: no email for tasks; then nothing at all.
    let prefs = get(&app, "/api/v1/notifications/preferences", &a.token, co).await;
    let task = prefs.body.as_array().unwrap().iter().find(|p| p["kind"] == "task.assigned").unwrap().clone();
    assert_eq!(task["email"], true);
    let approvals = prefs.body.as_array().unwrap().iter().find(|p| p["kind"] == "approval.requested").unwrap().clone();
    assert_eq!(approvals["email_available"], false);
    let r = call(
        &app,
        Method::PUT,
        "/api/v1/notifications/preferences",
        &a.token,
        co,
        Some(json!([{ "kind": "task.assigned", "in_app": true, "email": false }])),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let bad = call(
        &app,
        Method::PUT,
        "/api/v1/notifications/preferences",
        &a.token,
        co,
        Some(json!([{ "kind": "salary.changed", "in_app": true, "email": true }])),
    )
    .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
    post(&app, "/api/v1/tasks", &owner, co, json!({ "title": "Restock tulsi", "assignee_user_id": a.user })).await;
    let latest = get(&app, "/api/v1/notifications?unread=true", &a.token, co).await;
    assert_eq!(latest.body["unread"], 1);
    let lid: Uuid = latest.body["items"][0]["id"].as_str().unwrap().parse().unwrap();
    assert_eq!(email_status(&app, lid).await, "none", "no email after opting out");
    call(
        &app,
        Method::PUT,
        "/api/v1/notifications/preferences",
        &a.token,
        co,
        Some(json!([{ "kind": "task.assigned", "in_app": false, "email": false }])),
    )
    .await;
    post(&app, "/api/v1/tasks", &owner, co, json!({ "title": "Pack orders", "assignee_user_id": a.user })).await;
    assert_eq!(get(&app, "/api/v1/notifications/unread", &a.token, co).await.body["unread"], 1);
    // B's preferences are untouched by A's.
    let bp = get(&app, "/api/v1/notifications/preferences", &b.token, co).await;
    assert!(bp.body.as_array().unwrap().iter().all(|p| p["in_app"] == true));

    // Read all, dismiss, paging.
    let r = post(&app, "/api/v1/notifications/read-all", &a.token, co, json!({})).await;
    assert_eq!(r.body["unread"], 0);
    let inbox = get(&app, "/api/v1/notifications?limit=1", &a.token, co).await;
    assert_eq!(inbox.body["items"].as_array().unwrap().len(), 1);
    assert!(inbox.body["next"].is_string());
    let first = inbox.body["items"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(
        call(&app, Method::DELETE, &format!("/api/v1/notifications/{first}"), &a.token, co, None).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(get(&app, "/api/v1/notifications", &a.token, co).await.body["items"].as_array().unwrap().len(), 1);
    let _ = b.membership;
}
