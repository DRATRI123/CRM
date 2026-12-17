//! Phase 8a: workflow automation — build, publish, event-triggered runs,
//! step logs, waits, retries and pausing, end to end against PostgreSQL.

mod common;

use axum::http::{Method, StatusCode};
use common::{Req, Res, TestApp};
use serde_json::{Value, json};
use uuid::Uuid;

const PW: &str = "Saffron-Ledger-24";

/// The run queue is global: tests that drive the worker take turns, so each
/// one's runs (and emails) are executed by its own app.
static QUEUE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn call(app: &TestApp, method: Method, uri: &str, token: &str, company: Uuid, body: Option<Value>) -> Res {
    app.call(method, uri, body, Req { bearer: Some(token), company: Some(company), ..Default::default() }).await
}
async fn get(app: &TestApp, uri: &str, token: &str, company: Uuid) -> Res {
    call(app, Method::GET, uri, token, company, None).await
}
async fn post(app: &TestApp, uri: &str, token: &str, company: Uuid, body: Value) -> Res {
    call(app, Method::POST, uri, token, company, Some(body)).await
}
async fn patch(app: &TestApp, uri: &str, token: &str, company: Uuid, body: Value) -> Res {
    call(app, Method::PATCH, uri, token, company, Some(body)).await
}

async fn new_company(app: &TestApp, token: &str) -> Uuid {
    let r = app.post("/api/v1/companies", json!({ "name": "Shree Ayurveda" }), Some(token)).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    r.body["id"].as_str().unwrap().parse().unwrap()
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
    let access = get(app, "/api/v1/company/access", &token, company).await;
    let membership = access.body["membership_id"].as_str().unwrap().to_owned();
    let members = get(app, "/api/v1/members", owner, company).await;
    let user = members.body.as_array().unwrap().iter().find(|m| m["id"] == membership.as_str()).unwrap()["user_id"]
        .as_str()
        .unwrap()
        .to_owned();
    Person { token, user }
}

/// Run the worker until this run stops moving (other tests may share the queue).
async fn drain(app: &TestApp, owner: &str, co: Uuid, run: &str) -> Value {
    for _ in 0..20 {
        crm_api::automation::engine::run_due(&app.state, 50).await.unwrap();
        let r = get(app, &format!("/api/v1/workflow-runs/{run}"), owner, co).await;
        assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
        if !["queued", "running"].contains(&r.body["status"].as_str().unwrap()) {
            return r.body;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("run {run} did not settle");
}

async fn runs_of(app: &TestApp, owner: &str, co: Uuid, wf: &str) -> Vec<Value> {
    let r = get(app, &format!("/api/v1/workflows/{wf}/runs"), owner, co).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    r.body["data"].as_array().unwrap().clone()
}

#[tokio::test]
async fn new_lead_automation_end_to_end() {
    let _turn = QUEUE.lock().await;
    let Some(app) = common::app().await else { return };
    let (_, owner, _) = app.signup(PW).await;
    let co = new_company(&app, &owner).await;
    let manager = join(&app, &owner, co, "manager").await;
    let emp = join(&app, &owner, co, "employee").await;
    let rep = join(&app, &owner, co, "employee").await;

    // A custom field the workflow will set.
    let r = post(
        &app,
        "/api/v1/custom/modules/lead/fields",
        &owner,
        co,
        json!({ "label": "Stage note", "field_type": "text" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);

    // Permissions: employees see nothing; managers can look, not build.
    assert_eq!(get(&app, "/api/v1/workflows", &emp.token, co).await.status, StatusCode::FORBIDDEN);
    let r = get(&app, "/api/v1/workflows", &manager.token, co).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["can_manage"], false);
    assert!(r.body["catalog"]["entities"].as_array().unwrap().iter().any(|e| e["entity"] == "lead"));

    let definition = json!({
        "trigger": { "entity": "lead", "event": "created" },
        "conditions": { "mode": "all", "rules": [{ "field": "estimated_value", "op": "gte", "value": 50000 }] },
        "steps": [
            { "id": "s1", "type": "assign_owner", "config": { "users": [rep.user], "mode": "round_robin" } },
            { "id": "s2", "type": "create_task", "config": { "title": "Call {{full_name}}", "assignee": "owner",
                                                          "due_in_days": 1, "priority": "high" } },
            { "id": "s3", "type": "set_fields", "config": { "values": { "status": "contacted", "custom.stage_note": "auto: {{company_name}}" } } },
            { "id": "s4", "type": "add_note", "config": { "body": "Routed by automation" } },
            { "id": "s5", "type": "send_email", "config": { "to": "owner", "subject": "New lead {{full_name}}", "body": "Value {{estimated_value}}" } }
        ]
    });
    let body = json!({ "name": "Route big leads", "definition": definition });
    assert_eq!(post(&app, "/api/v1/workflows", &manager.token, co, body.clone()).await.status, StatusCode::FORBIDDEN);
    let bad = json!({ "name": "Bad", "definition": { "trigger": { "entity": "lead", "event": "won" } } });
    assert_eq!(post(&app, "/api/v1/workflows", &owner, co, bad).await.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = post(&app, "/api/v1/workflows", &owner, co, body).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let wf = r.body["id"].as_str().unwrap().to_owned();
    assert_eq!(r.body["is_active"], false);
    assert_eq!(r.body["has_draft_changes"], true);

    // Drafts do nothing.
    let lead = |name: &str, value: &str| json!({ "full_name": name, "company_name": "Vaidya Clinic", "estimated_value": value });
    let r = post(&app, "/api/v1/leads", &owner, co, lead("Before Publish", "90000")).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    assert!(runs_of(&app, &owner, co, &wf).await.is_empty());

    // Publish → version 1, live.
    let r = post(&app, &format!("/api/v1/workflows/{wf}/publish"), &owner, co, json!({ "version": 1 })).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["published_version"], 1);
    assert_eq!(r.body["is_active"], true);
    assert_eq!(r.body["has_draft_changes"], false);
    assert_eq!(r.body["versions"].as_array().unwrap().len(), 1);

    // A small lead does not match the conditions; a big one does.
    post(&app, "/api/v1/leads", &owner, co, lead("Small Fry", "1000")).await;
    assert!(runs_of(&app, &owner, co, &wf).await.is_empty());
    let r = post(&app, "/api/v1/leads", &owner, co, lead("Dr. Kavya Rao", "75000")).await;
    let lead_id = r.body["id"].as_str().unwrap().to_owned();
    let runs = runs_of(&app, &owner, co, &wf).await;
    assert_eq!(runs.len(), 1);
    // Queued (another test's worker may already have picked it up).
    assert_eq!(runs[0]["record_label"], "Dr. Kavya Rao");
    let run = runs[0]["id"].as_str().unwrap().to_owned();

    let done = drain(&app, &owner, co, &run).await;
    assert_eq!(done["status"], "succeeded", "{done:?}");
    let logs = done["logs"].as_array().unwrap();
    assert_eq!(logs.len(), 5, "{logs:?}");
    assert!(logs.iter().all(|l| l["status"] == "succeeded"), "{logs:?}");
    assert_eq!(done["steps"].as_array().unwrap().len(), 5);

    // Effects: owner, status, custom value, a task for the rep, a note, an email.
    let l = get(&app, &format!("/api/v1/leads/{lead_id}"), &owner, co).await;
    assert_eq!(l.body["owner_user_id"], rep.user.as_str());
    assert_eq!(l.body["status"], "contacted");
    assert_eq!(l.body["custom_data"]["stage_note"], "auto: Vaidya Clinic");
    let tasks = get(&app, "/api/v1/tasks?q=Kavya", &rep.token, co).await;
    assert_eq!(tasks.body["total"], 1, "{:?}", tasks.body);
    assert_eq!(tasks.body["data"][0]["title"], "Call Dr. Kavya Rao");
    assert_eq!(tasks.body["data"][0]["priority"], "high");
    let acts = get(&app, &format!("/api/v1/crm/timeline?lead_id={lead_id}"), &owner, co).await;
    assert!(acts.body.to_string().contains("Routed by automation"), "{:?}", acts.body);
    assert!(app.outbox.lock().unwrap().iter().any(|m| m.subject == "New lead Dr. Kavya Rao"));

    // Workflow changes do not start other workflows: an "updated" automation stays idle.
    let watch = json!({ "name": "Watch updates", "definition": {
        "trigger": { "entity": "lead", "event": "updated", "field": "status" },
        "steps": [{ "id": "a", "type": "add_note", "config": { "body": "status moved" } }] } });
    let r = post(&app, "/api/v1/workflows", &owner, co, watch).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let w2 = r.body["id"].as_str().unwrap().to_owned();
    post(&app, &format!("/api/v1/workflows/{w2}/publish"), &owner, co, json!({ "version": 1 })).await;
    assert!(runs_of(&app, &owner, co, &w2).await.is_empty());
    // …but a person's change does, only when the watched field changes.
    let ver = l.body["version"].as_i64().unwrap();
    let r =
        patch(&app, &format!("/api/v1/leads/{lead_id}"), &owner, co, json!({ "version": ver, "title": "Director" }))
            .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert!(runs_of(&app, &owner, co, &w2).await.is_empty());
    let ver = r.body["version"].as_i64().unwrap();
    let r =
        patch(&app, &format!("/api/v1/leads/{lead_id}"), &owner, co, json!({ "version": ver, "status": "qualified" }))
            .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(runs_of(&app, &owner, co, &w2).await.len(), 1);

    // Failure and retry: a set_fields value the field refuses fails three times.
    let r = get(&app, &format!("/api/v1/workflows/{wf}"), &owner, co).await;
    let mut def = r.body["definition"].clone();
    def["steps"] = json!([{ "id": "x", "type": "set_fields", "config": { "values": { "status": "converted" } } }]);
    let v = r.body["version"].as_i64().unwrap();
    let r =
        patch(&app, &format!("/api/v1/workflows/{wf}"), &owner, co, json!({ "version": v, "definition": def })).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["has_draft_changes"], true);
    let v = r.body["version"].as_i64().unwrap();
    let r = post(&app, &format!("/api/v1/workflows/{wf}/publish"), &owner, co, json!({ "version": v })).await;
    assert_eq!(r.body["published_version"], 2);
    let r = post(&app, &format!("/api/v1/workflows/{wf}/test"), &owner, co, json!({ "record_id": lead_id })).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    assert_eq!(r.body["conditions_met"], true);
    let run2 = r.body["run_id"].as_str().unwrap().to_owned();
    let d = drain(&app, &owner, co, &run2).await;
    assert_eq!(d["status"], "retrying", "{d:?}");
    assert_eq!(d["attempts"], 1);
    for _ in 0..2 {
        sqlx::query("UPDATE workflow_runs SET next_attempt_at = now() WHERE id = $1::uuid")
            .bind(&run2)
            .execute(&app.db.owner)
            .await
            .unwrap();
        drain(&app, &owner, co, &run2).await;
    }
    let d = get(&app, &format!("/api/v1/workflow-runs/{run2}"), &owner, co).await.body;
    assert_eq!(d["status"], "failed", "{d:?}");
    assert_eq!(d["logs"].as_array().unwrap().len(), 3);
    assert!(d["last_error"].as_str().unwrap().contains("status"), "{d:?}");
    assert_eq!(
        post(&app, &format!("/api/v1/workflow-runs/{run2}/retry"), &manager.token, co, json!({})).await.status,
        StatusCode::FORBIDDEN
    );
    let r = post(&app, &format!("/api/v1/workflow-runs/{run2}/retry"), &owner, co, json!({})).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["status"], "queued");
    assert_eq!(
        post(&app, &format!("/api/v1/workflow-runs/{run2}/retry"), &owner, co, json!({})).await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );

    // Waits park the run; pausing cancels what has not finished.
    let r = get(&app, &format!("/api/v1/workflows/{wf}"), &owner, co).await;
    let mut def = r.body["definition"].clone();
    def["steps"] = json!([
        { "id": "w", "type": "wait", "config": { "amount": 2, "unit": "days" } },
        { "id": "n", "type": "add_note", "config": { "body": "two days later" } }]);
    let v = r.body["version"].as_i64().unwrap();
    let v = patch(&app, &format!("/api/v1/workflows/{wf}"), &owner, co, json!({ "version": v, "definition": def }))
        .await
        .body["version"]
        .as_i64()
        .unwrap();
    let r = post(&app, &format!("/api/v1/workflows/{wf}/publish"), &owner, co, json!({ "version": v })).await;
    let v = r.body["version"].as_i64().unwrap();
    let run3 = post(&app, &format!("/api/v1/workflows/{wf}/test"), &owner, co, json!({ "record_id": lead_id }))
        .await
        .body["run_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let d = drain(&app, &owner, co, &run3).await;
    assert_eq!(d["status"], "waiting", "{d:?}");
    assert_eq!(d["next_step"], 1);
    assert_eq!(d["logs"][0]["status"], "waiting");
    let r =
        post(&app, &format!("/api/v1/workflows/{wf}/activate"), &owner, co, json!({ "version": v, "active": false }))
            .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let d = get(&app, &format!("/api/v1/workflow-runs/{run3}"), &owner, co).await.body;
    assert_eq!(d["status"], "cancelled");
    // The queued retry was cancelled too, and paused workflows get no new runs.
    assert_eq!(get(&app, &format!("/api/v1/workflow-runs/{run2}"), &owner, co).await.body["status"], "cancelled");
    let before = runs_of(&app, &owner, co, &wf).await.len();
    post(&app, "/api/v1/leads", &owner, co, lead("While Paused", "99000")).await;
    assert_eq!(runs_of(&app, &owner, co, &wf).await.len(), before);

    // Another company sees none of it.
    let (_, other, _) = app.signup(PW).await;
    let co2 = new_company(&app, &other).await;
    assert_eq!(get(&app, &format!("/api/v1/workflows/{wf}"), &other, co2).await.status, StatusCode::NOT_FOUND);
    assert_eq!(get(&app, &format!("/api/v1/workflow-runs/{run}"), &other, co2).await.status, StatusCode::NOT_FOUND);

    // Delete.
    let r = call(&app, Method::DELETE, &format!("/api/v1/workflows/{wf}"), &owner, co, None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    let list = get(&app, "/api/v1/workflows", &owner, co).await;
    assert_eq!(list.body["data"].as_array().unwrap().len(), 1);
    let _ = emp.token;
}

async fn approval_of(app: &TestApp, token: &str, co: Uuid) -> Value {
    let r = get(app, "/api/v1/approvals", token, co).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    r.body
}

#[tokio::test]
async fn approvals_in_sequence_reject_expire_and_cancel() {
    let _turn = QUEUE.lock().await;
    let Some(app) = common::app().await else { return };
    let (_, owner, _) = app.signup(PW).await;
    let co = new_company(&app, &owner).await;
    let manager = join(&app, &owner, co, "manager").await;
    let rep = join(&app, &owner, co, "employee").await;
    let outsider = join(&app, &owner, co, "employee").await;
    // The rep reports to the manager.
    sqlx::query(
        "UPDATE company_memberships SET reports_to_id = (SELECT id FROM company_memberships WHERE company_id = $1 AND user_id = $2::uuid)
          WHERE company_id = $1 AND user_id = $3::uuid",
    )
    .bind(co)
    .bind(&manager.user)
    .bind(&rep.user)
    .execute(&app.db.owner)
    .await
    .unwrap();
    let owner_user: String =
        sqlx::query_scalar("SELECT user_id::text FROM company_memberships WHERE company_id = $1 AND is_owner")
            .bind(co)
            .fetch_one(&app.db.owner)
            .await
            .unwrap();

    let def = json!({
        "trigger": { "entity": "lead", "event": "created" },
        "steps": [
            { "id": "ok", "type": "request_approval", "config": { "approvers": ["owner_manager", owner_user], "mode": "sequence",
              "title": "Discount for {{full_name}}", "details": "Asked by {{owner_name}}", "expires_in_days": 3 } },
            { "id": "note", "type": "add_note", "config": { "body": "approved discount" } }
        ]
    });
    let bad = json!({ "name": "x", "definition": { "trigger": { "entity": "lead", "event": "created" },
        "steps": [{ "id": "a", "type": "request_approval", "config": { "approvers": [], "mode": "any", "title": "t" } }] } });
    // Drafts may be unfinished; publishing checks every step.
    let r = post(&app, "/api/v1/workflows", &owner, co, bad).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let bad_id = r.body["id"].as_str().unwrap().to_owned();
    let r = post(&app, &format!("/api/v1/workflows/{bad_id}/publish"), &owner, co, json!({ "version": 1 })).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "empty approvers cannot be published");
    assert!(r.body.to_string().contains("steps.0.approvers"), "{:?}", r.body);
    let r =
        post(&app, "/api/v1/workflows", &owner, co, json!({ "name": "Discount approval", "definition": def })).await;
    let wf = r.body["id"].as_str().unwrap().to_owned();
    let r = post(&app, &format!("/api/v1/workflows/{wf}/publish"), &owner, co, json!({ "version": 1 })).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);

    // 1. Sequence: manager first, then the owner; both approve.
    let lead = |n: &str| json!({ "full_name": n });
    post(&app, "/api/v1/leads", &rep.token, co, lead("Asha Vaidya")).await;
    let run = runs_of(&app, &owner, co, &wf).await[0]["id"].as_str().unwrap().to_owned();
    let d = drain(&app, &owner, co, &run).await;
    assert_eq!(d["status"], "waiting", "{d:?}");
    assert!(d["logs"][0]["message"].as_str().unwrap().contains("waiting for approval"), "{d:?}");
    let m = approval_of(&app, &manager.token, co).await;
    assert_eq!(m["waiting_for_me"], 1);
    let req = m["data"][0].clone();
    let id = req["id"].as_str().unwrap().to_owned();
    assert_eq!(req["title"], "Discount for Asha Vaidya");
    assert_eq!(req["my_turn"], true);
    assert_eq!(req["approvers"].as_array().unwrap().len(), 2);
    {
        let outbox = app.outbox.lock().unwrap();
        assert!(
            outbox.iter().any(|m| m.subject == "Approval needed: Discount for Asha Vaidya" && m.body.contains(&id))
        );
    }
    let o = approval_of(&app, &owner, co).await;
    assert_eq!(o["waiting_for_me"], 0, "not the owner's turn yet");
    assert_eq!(o["data"][0]["my_turn"], false);
    let decide = |d: &str| json!({ "decision": d, "comment": "fine" });
    assert_eq!(
        post(&app, &format!("/api/v1/approvals/{id}/decide"), &owner, co, decide("approved")).await.status,
        StatusCode::CONFLICT
    );
    assert_eq!(get(&app, &format!("/api/v1/approvals/{id}"), &outsider.token, co).await.status, StatusCode::NOT_FOUND);
    assert_eq!(
        post(&app, &format!("/api/v1/approvals/{id}/decide"), &outsider.token, co, decide("approved")).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(get(&app, "/api/v1/approvals?box=all", &rep.token, co).await.status, StatusCode::FORBIDDEN);
    let r = post(&app, &format!("/api/v1/approvals/{id}/decide"), &manager.token, co, decide("approved")).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["status"], "pending");
    assert_eq!(get(&app, "/api/v1/approvals/count", &owner, co).await.body["waiting_for_me"], 1);
    let r = post(&app, &format!("/api/v1/approvals/{id}/decide"), &owner, co, decide("approved")).await;
    assert_eq!(r.body["status"], "approved");
    assert_eq!(
        post(&app, &format!("/api/v1/approvals/{id}/decide"), &owner, co, decide("approved")).await.status,
        StatusCode::CONFLICT
    );
    let d = drain(&app, &owner, co, &run).await;
    assert_eq!(d["status"], "succeeded", "{d:?}");
    let msgs: Vec<&str> = d["logs"].as_array().unwrap().iter().map(|l| l["message"].as_str().unwrap()).collect();
    assert!(msgs.iter().any(|m| m.starts_with("approved by")), "{msgs:?}");
    assert!(msgs.contains(&"note added"), "{msgs:?}");
    assert_eq!(approval_of(&app, &manager.token, co).await["waiting_for_me"], 0);
    let decided = get(&app, "/api/v1/approvals?box=decided", &manager.token, co).await;
    assert_eq!(decided.body["total"], 1);

    // 2. A rejection ends the run without the remaining steps.
    post(&app, "/api/v1/leads", &rep.token, co, lead("Bhavin Rao")).await;
    let run2 = runs_of(&app, &owner, co, &wf).await[0]["id"].as_str().unwrap().to_owned();
    drain(&app, &owner, co, &run2).await;
    let id2 = approval_of(&app, &manager.token, co).await["data"][0]["id"].as_str().unwrap().to_owned();
    let r = post(
        &app,
        &format!("/api/v1/approvals/{id2}/decide"),
        &manager.token,
        co,
        json!({ "decision": "rejected", "comment": "too steep" }),
    )
    .await;
    assert_eq!(r.body["status"], "rejected");
    let d = get(&app, &format!("/api/v1/workflow-runs/{run2}"), &owner, co).await.body;
    assert_eq!(d["status"], "succeeded");
    let last = d["logs"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(last["status"], "skipped");
    assert!(last["message"].as_str().unwrap().contains("too steep"));
    assert!(!d["logs"].to_string().contains("note added"));

    // 3. No decision before expiry: the run stops when the worker notices.
    post(&app, "/api/v1/leads", &rep.token, co, lead("Charu Iyer")).await;
    let run3 = runs_of(&app, &owner, co, &wf).await[0]["id"].as_str().unwrap().to_owned();
    drain(&app, &owner, co, &run3).await;
    sqlx::query("UPDATE approval_requests SET expires_at = now() - interval '1 minute' WHERE run_id = $1::uuid")
        .bind(&run3)
        .execute(&app.db.owner)
        .await
        .unwrap();
    sqlx::query("UPDATE workflow_runs SET next_attempt_at = now() WHERE id = $1::uuid")
        .bind(&run3)
        .execute(&app.db.owner)
        .await
        .unwrap();
    let d = drain(&app, &owner, co, &run3).await;
    assert_eq!(d["status"], "succeeded", "{d:?}");
    assert!(d["logs"].to_string().contains("expired"));
    let all = get(&app, "/api/v1/approvals?box=all&status=expired", &owner, co).await;
    assert_eq!(all.body["total"], 1, "{:?}", all.body);

    // 4. Cancelling the run withdraws its request.
    post(&app, "/api/v1/leads", &rep.token, co, lead("Dev Shah")).await;
    let run4 = runs_of(&app, &owner, co, &wf).await[0]["id"].as_str().unwrap().to_owned();
    drain(&app, &owner, co, &run4).await;
    let r = post(&app, &format!("/api/v1/workflow-runs/{run4}/cancel"), &owner, co, json!({})).await;
    assert_eq!(r.status, StatusCode::OK);
    let all = get(&app, "/api/v1/approvals?box=all&status=cancelled", &owner, co).await;
    assert_eq!(all.body["total"], 1);
    assert_eq!(approval_of(&app, &manager.token, co).await["waiting_for_me"], 0);
}
