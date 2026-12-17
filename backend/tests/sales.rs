//! Phase 6a: pipelines, the opportunity board, quotations → orders with
//! exact totals, and targets with commission — end to end against
//! PostgreSQL with RLS, including scope filtering.

mod common;

use axum::http::{Method, StatusCode};
use common::{Req, Res, TestApp};
use serde_json::{Value, json};
use uuid::Uuid;

const PW: &str = "Saffron-Ledger-24";

async fn call(app: &TestApp, method: Method, uri: &str, token: &str, company: Uuid, body: Option<Value>) -> Res {
    app.call(method, uri, body, Req { bearer: Some(token), company: Some(company), ..Default::default() }).await
}

async fn get(app: &TestApp, uri: &str, token: &str, company: Uuid) -> Res {
    call(app, Method::GET, uri, token, company, None).await
}

async fn send(app: &TestApp, method: Method, uri: &str, token: &str, company: Uuid, body: Value) -> Res {
    call(app, method, uri, token, company, Some(body)).await
}

async fn post(app: &TestApp, uri: &str, token: &str, company: Uuid, body: Value) -> Res {
    send(app, Method::POST, uri, token, company, body).await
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
    membership: String,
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
    Person { token, membership, user }
}

async fn reports_to(app: &TestApp, owner: &str, co: Uuid, member: &str, manager: &str) {
    let list = get(app, "/api/v1/members", owner, co).await;
    let m = list.body.as_array().unwrap().iter().find(|m| m["id"] == member).unwrap().clone();
    let r = send(
        app,
        Method::PATCH,
        &format!("/api/v1/members/{member}"),
        owner,
        co,
        json!({ "version": m["version"], "reports_to_id": manager }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
}

async fn customer(app: &TestApp, token: &str, co: Uuid, name: &str) -> String {
    let r = post(app, "/api/v1/customers", token, co, json!({ "kind": "business", "display_name": name })).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    r.body["id"].as_str().unwrap().to_owned()
}

fn column<'a>(board: &'a Value, stage: &Value) -> &'a Value {
    board["columns"].as_array().unwrap().iter().find(|c| c["stage_id"] == *stage).unwrap()
}

fn card_ids(col: &Value) -> Vec<String> {
    col["items"].as_array().unwrap().iter().map(|i| i["id"].as_str().unwrap().to_owned()).collect()
}

#[tokio::test]
async fn board_moves_cards_with_versions_and_scope() {
    let Some(app) = common::app().await else { return };
    let (_, owner, _) = app.signup(PW).await;
    let co = new_company(&app, &owner).await;
    let manager = join(&app, &owner, co, "manager").await;
    let alice = join(&app, &owner, co, "employee").await;
    let bob = join(&app, &owner, co, "employee").await;
    reports_to(&app, &owner, co, &alice.membership, &manager.membership).await;

    let pipelines = get(&app, "/api/v1/pipelines", &alice.token, co).await;
    assert_eq!(pipelines.status, StatusCode::OK);
    let p = &pipelines.body[0];
    assert_eq!(p["is_default"], true);
    let stages = p["stages"].as_array().unwrap();
    assert_eq!(stages.len(), 6, "default stages seeded");
    let kinds: Vec<&str> = stages.iter().map(|s| s["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["open", "open", "open", "open", "won", "lost"]);
    let (first, second, won, lost) =
        (stages[0]["id"].clone(), stages[1]["id"].clone(), stages[4]["id"].clone(), stages[5]["id"].clone());

    let cust = customer(&app, &alice.token, co, "Rao Wellness").await;
    let mk = |title: &'static str| {
        let (app, tok, cust) = (&app, alice.token.clone(), cust.clone());
        async move {
            let r = post(
                app,
                "/api/v1/opportunities",
                &tok,
                co,
                json!({ "title": title, "customer_id": cust, "amount": "1,20,000", "expected_close_date": "2027-01-15" }),
            )
            .await;
            assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
            r.body
        }
    };
    let a = mk("Retreat package").await;
    let b = mk("Clinic supplies").await;
    assert_eq!(a["stage_id"], first, "defaults to the first open stage");
    assert_eq!(a["amount"], "120000.00");
    assert_eq!(a["probability"], 10);
    assert_eq!(a["weighted_amount"], "12000.00");
    assert_eq!(a["currency"], "INR");

    let board = get(&app, "/api/v1/opportunities/board", &alice.token, co).await;
    assert_eq!(board.status, StatusCode::OK, "{:?}", board.body);
    let (aid, bid) = (a["id"].as_str().unwrap().to_owned(), b["id"].as_str().unwrap().to_owned());
    assert_eq!(card_ids(column(&board.body, &first)), [bid.clone(), aid.clone()], "new cards go on top");
    assert_eq!(column(&board.body, &first)["total"], "240000.00");

    // Reorder within the stage: a back on top.
    let r = post(
        &app,
        &format!("/api/v1/opportunities/{aid}/move"),
        &alice.token,
        co,
        json!({ "version": a["version"], "stage_id": first }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let a_v = r.body["version"].clone();
    let board = get(&app, "/api/v1/opportunities/board", &alice.token, co).await;
    assert_eq!(card_ids(column(&board.body, &first)), [aid.clone(), bid.clone()]);

    // A stale version is refused.
    let r = post(
        &app,
        &format!("/api/v1/opportunities/{aid}/move"),
        &alice.token,
        co,
        json!({ "version": a["version"], "stage_id": second }),
    )
    .await;
    assert_eq!(r.status, StatusCode::CONFLICT, "{:?}", r.body);

    // Move to the next stage: probability follows the stage.
    let r = post(
        &app,
        &format!("/api/v1/opportunities/{aid}/move"),
        &alice.token,
        co,
        json!({ "version": a_v, "stage_id": second }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["probability"], 25);
    assert_eq!(r.body["stage_name"], "Needs analysis");

    // after_id must be in the target stage.
    let r2 = post(
        &app,
        &format!("/api/v1/opportunities/{bid}/move"),
        &alice.token,
        co,
        json!({ "version": b["version"], "stage_id": first, "after_id": aid }),
    )
    .await;
    assert_eq!(r2.status, StatusCode::UNPROCESSABLE_ENTITY, "{:?}", r2.body);

    // Lose it with a reason, then reopen it.
    let r = post(
        &app,
        &format!("/api/v1/opportunities/{aid}/move"),
        &alice.token,
        co,
        json!({ "version": r.body["version"], "stage_id": lost, "lost_reason": "Budget moved to next year" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["status"], "lost");
    assert_eq!(r.body["probability"], 0);
    assert_eq!(r.body["lost_reason"], "Budget moved to next year");
    assert!(r.body["closed_at"].is_string());
    let r = post(
        &app,
        &format!("/api/v1/opportunities/{aid}/move"),
        &alice.token,
        co,
        json!({ "version": r.body["version"], "stage_id": second }),
    )
    .await;
    assert_eq!(r.body["status"], "open");
    assert!(r.body["closed_at"].is_null());
    assert!(r.body["lost_reason"].is_null());

    // Timeline: system events plus a logged call.
    let r = post(
        &app,
        "/api/v1/crm/activities",
        &alice.token,
        co,
        json!({ "opportunity_id": aid, "kind": "call", "body": "Called the founder about dates." }),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let tl = get(&app, &format!("/api/v1/crm/timeline?opportunity_id={aid}"), &alice.token, co).await;
    let events: Vec<&str> = tl.body.as_array().unwrap().iter().filter_map(|e| e["event"].as_str()).collect();
    assert!(
        events.contains(&"lost") && events.contains(&"reopened") && events.contains(&"stage_changed"),
        "{events:?}"
    );
    let opp = get(&app, &format!("/api/v1/opportunities/{aid}"), &alice.token, co).await;
    assert!(opp.body["last_activity_at"].is_string());

    // Scope: Bob (own) sees nothing of Alice's; her manager (team) sees all.
    let r = get(&app, "/api/v1/opportunities/board", &bob.token, co).await;
    assert!(r.body["columns"].as_array().unwrap().iter().all(|c| c["count"] == 0));
    let r = get(&app, &format!("/api/v1/opportunities/{aid}"), &bob.token, co).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = get(&app, "/api/v1/opportunities?status=all", &manager.token, co).await;
    assert_eq!(r.body["total"], 2);
    let r = post(
        &app,
        &format!("/api/v1/opportunities/{bid}/move"),
        &bob.token,
        co,
        json!({ "version": b["version"], "stage_id": won }),
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = get(&app, &format!("/api/v1/crm/timeline?opportunity_id={aid}"), &bob.token, co).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);

    // Employees cannot hand opportunities to others.
    let r = post(
        &app,
        &format!("/api/v1/opportunities/{bid}/assign"),
        &alice.token,
        co,
        json!({ "version": b["version"], "owner_user_id": bob.user }),
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = post(
        &app,
        &format!("/api/v1/opportunities/{bid}/assign"),
        &manager.token,
        co,
        json!({ "version": b["version"], "owner_user_id": manager.user }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);

    // Summary in scope.
    let s = get(&app, "/api/v1/sales/summary", &alice.token, co).await;
    assert_eq!(s.status, StatusCode::OK, "{:?}", s.body);
    assert_eq!(s.body["open_count"], 1, "only her own remains visible");
    assert_eq!(s.body["open_value"], "120000.00");
    assert_eq!(s.body["weighted_value"], "30000.00");
}

#[tokio::test]
async fn quotation_becomes_an_order_with_exact_totals() {
    let Some(app) = common::app().await else { return };
    let (_, owner, _) = app.signup(PW).await;
    let co = new_company(&app, &owner).await;
    let alice = join(&app, &owner, co, "employee").await;
    let bob = join(&app, &owner, co, "employee").await;
    let cust = customer(&app, &alice.token, co, "Mehta Organics").await;
    let other = customer(&app, &alice.token, co, "Iyer Pharma").await;
    let opp = post(
        &app,
        "/api/v1/opportunities",
        &alice.token,
        co,
        json!({ "title": "Herbal range", "customer_id": cust, "amount": "1923.74" }),
    )
    .await
    .body;
    let oid = opp["id"].as_str().unwrap().to_owned();

    // The opportunity's customer is used; a different one is refused.
    let r = post(&app, "/api/v1/quotations", &alice.token, co, json!({ "opportunity_id": oid, "customer_id": other }))
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{:?}", r.body);
    let r = post(&app, "/api/v1/quotations", &alice.token, co, json!({ "opportunity_id": oid })).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let q = r.body;
    let qid = q["id"].as_str().unwrap().to_owned();
    assert!(q["number"].as_str().unwrap().starts_with("Q-") && q["number"].as_str().unwrap().ends_with("-0001"));
    assert_eq!(q["customer_id"], cust.as_str());
    assert_eq!(q["status"], "draft");

    // Nothing to send yet.
    let r = post(
        &app,
        &format!("/api/v1/quotations/{qid}/status"),
        &alice.token,
        co,
        json!({ "version": q["version"], "status": "sent" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{:?}", r.body);

    let lines = json!([
        { "description": "Ashwagandha churna 100 g", "quantity": "2", "unit": "jar", "unit_price": "349.50",
          "discount_pct": "5", "tax_pct": "12" },
        { "description": "Consultation", "quantity": "1", "unit_price": "1000", "tax_pct": "18" }
    ]);
    let r = send(
        &app,
        Method::PATCH,
        &format!("/api/v1/quotations/{qid}"),
        &alice.token,
        co,
        json!({ "version": q["version"], "lines": lines, "terms": "50% advance" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let q = r.body;
    let l0 = &q["lines"][0];
    assert_eq!(
        (l0["gross"].as_str(), l0["net"].as_str(), l0["tax"].as_str()),
        (Some("699.00"), Some("664.05"), Some("79.69"))
    );
    assert_eq!(l0["amount"], "743.74");
    assert_eq!(q["subtotal"], "1699.00");
    assert_eq!(q["discount_total"], "34.95");
    assert_eq!(q["tax_total"], "259.69");
    assert_eq!(q["total"], "1923.74");

    // Status rules.
    let r = post(
        &app,
        &format!("/api/v1/quotations/{qid}/status"),
        &alice.token,
        co,
        json!({ "version": q["version"], "status": "accepted" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::CONFLICT, "draft → accepted is not allowed");
    let r = post(
        &app,
        &format!("/api/v1/quotations/{qid}/status"),
        &alice.token,
        co,
        json!({ "version": q["version"], "status": "sent" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let q = r.body;
    assert!(q["sent_at"].is_string());
    let r = send(
        &app,
        Method::PATCH,
        &format!("/api/v1/quotations/{qid}"),
        &alice.token,
        co,
        json!({ "version": q["version"], "notes": "x" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::CONFLICT, "sent quotations are not edited in place");
    let r = call(&app, Method::DELETE, &format!("/api/v1/quotations/{qid}"), &alice.token, co, None).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "employees cannot delete quotations");
    let r = get(&app, &format!("/api/v1/quotations/{qid}"), &bob.token, co).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "another employee's quotation is out of scope");

    // Convert to an order: same lines and totals, quotation accepted, opportunity won.
    let r =
        post(&app, &format!("/api/v1/quotations/{qid}/order"), &alice.token, co, json!({ "version": q["version"] }))
            .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let order_id = r.body["order_id"].as_str().unwrap().to_owned();
    assert!(r.body["number"].as_str().unwrap().starts_with("SO-"));
    let r2 =
        post(&app, &format!("/api/v1/quotations/{qid}/order"), &alice.token, co, json!({ "version": q["version"] }))
            .await;
    assert!(r2.status == StatusCode::CONFLICT, "{:?}", r2.body);
    let q = get(&app, &format!("/api/v1/quotations/{qid}"), &alice.token, co).await.body;
    assert_eq!(q["status"], "accepted");
    assert_eq!(q["order_id"], order_id.as_str());
    let o = get(&app, &format!("/api/v1/sales-orders/{order_id}"), &alice.token, co).await;
    assert_eq!(o.status, StatusCode::OK, "{:?}", o.body);
    assert_eq!(o.body["total"], "1923.74");
    assert_eq!(o.body["lines"].as_array().unwrap().len(), 2);
    assert_eq!(o.body["quotation_number"], q["number"]);
    assert_eq!(o.body["status"], "confirmed");
    let opp = get(&app, &format!("/api/v1/opportunities/{oid}"), &alice.token, co).await.body;
    assert_eq!(opp["status"], "won");
    assert_eq!(opp["stage_name"], "Won");

    // Orders: employees can create but not fulfil (no orders.edit); owners can.
    let r = post(
        &app,
        &format!("/api/v1/sales-orders/{order_id}/status"),
        &alice.token,
        co,
        json!({ "version": o.body["version"], "status": "fulfilled" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = post(
        &app,
        &format!("/api/v1/sales-orders/{order_id}/status"),
        &owner,
        co,
        json!({ "version": o.body["version"], "status": "cancelled" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "a reason is required to cancel");
    let r = post(
        &app,
        &format!("/api/v1/sales-orders/{order_id}/status"),
        &owner,
        co,
        json!({ "version": o.body["version"], "status": "fulfilled" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let r = post(
        &app,
        &format!("/api/v1/sales-orders/{order_id}/status"),
        &owner,
        co,
        json!({ "version": r.body["version"], "status": "cancelled", "reason": "x" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::CONFLICT);

    // A direct order needs lines; numbers keep counting.
    let r = post(&app, "/api/v1/sales-orders", &alice.token, co, json!({ "customer_id": cust, "lines": [] })).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = post(
        &app,
        "/api/v1/sales-orders",
        &alice.token,
        co,
        json!({ "customer_id": cust,
        "lines": [{ "description": "Triphala 60 tabs", "quantity": "3", "unit_price": "120", "tax_pct": "5" }] }),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    assert!(r.body["number"].as_str().unwrap().ends_with("-0002"));
    assert_eq!(r.body["total"], "378.00");

    // Opportunity timeline tells the story.
    let tl = get(&app, &format!("/api/v1/crm/timeline?opportunity_id={oid}"), &alice.token, co).await;
    let events: Vec<&str> = tl.body.as_array().unwrap().iter().filter_map(|e| e["event"].as_str()).collect();
    for e in ["quote_created", "quote_sent", "order_created", "won"] {
        assert!(events.contains(&e), "{e} missing from {events:?}");
    }
    // The opportunity with an order is kept.
    let r = call(&app, Method::DELETE, &format!("/api/v1/opportunities/{oid}"), &owner, co, None).await;
    assert_eq!(r.status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn targets_track_achievement_and_commission() {
    let Some(app) = common::app().await else { return };
    let (_, owner, _) = app.signup(PW).await;
    let co = new_company(&app, &owner).await;
    let alice = join(&app, &owner, co, "employee").await;
    let bob = join(&app, &owner, co, "employee").await;
    let cust = customer(&app, &alice.token, co, "Joshi Clinic").await;
    let s = get(&app, "/api/v1/sales/summary", &owner, co).await.body;
    let (start, end) = (s["period_start"].clone(), s["period_end"].clone());

    let body = json!({ "user_id": alice.user, "period_start": start, "period_end": end, "amount": "10000",
                       "commission_rate": "2.5" });
    let r = post(&app, "/api/v1/sales-targets", &alice.token, co, body.clone()).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "employees cannot set targets");
    let r = post(&app, "/api/v1/sales-targets", &owner, co, body.clone()).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let tid = r.body["id"].as_str().unwrap().to_owned();
    assert_eq!(r.body["achieved"], "0.00");
    let r = post(&app, "/api/v1/sales-targets", &owner, co, body).await;
    assert_eq!(r.status, StatusCode::CONFLICT, "one target per person and period");
    let r = post(
        &app,
        "/api/v1/sales-targets",
        &owner,
        co,
        json!({ "user_id": alice.user, "period_start": end, "period_end": start, "amount": "1" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);

    let r = post(&app, "/api/v1/sales-orders", &alice.token, co, json!({ "customer_id": cust, "order_date": start,
        "lines": [{ "description": "Panchakarma package", "quantity": "1", "unit_price": "1630.29", "tax_pct": "18" }] })).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    assert_eq!(r.body["total"], "1923.74");

    let mine = get(&app, "/api/v1/sales-targets", &alice.token, co).await;
    assert_eq!(mine.status, StatusCode::OK, "{:?}", mine.body);
    let t = &mine.body["data"][0];
    assert_eq!(t["id"], tid.as_str());
    assert_eq!(t["achieved"], "1923.74");
    assert_eq!(t["achieved_pct"], "19.2");
    assert_eq!(t["commission"], "48.09");
    assert_eq!(t["orders_count"], 1);
    assert_eq!(t["can_manage"], false);
    assert_eq!(mine.body["can_manage"], false);
    let theirs = get(&app, "/api/v1/sales-targets", &bob.token, co).await;
    assert_eq!(theirs.body["data"].as_array().unwrap().len(), 0, "own scope hides other people's targets");

    let r = send(
        &app,
        Method::PATCH,
        &format!("/api/v1/sales-targets/{tid}"),
        &owner,
        co,
        json!({ "version": t["version"], "commission_rate": "4" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["commission"], "76.95");
    let r = call(&app, Method::DELETE, &format!("/api/v1/sales-targets/{tid}"), &owner, co, None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn pipelines_and_stages_are_managed_safely() {
    let Some(app) = common::app().await else { return };
    let (_, owner, _) = app.signup(PW).await;
    let co = new_company(&app, &owner).await;
    let alice = join(&app, &owner, co, "employee").await;

    let r = post(&app, "/api/v1/pipelines", &alice.token, co, json!({ "name": "Wholesale", "stages": [] })).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = post(&app, "/api/v1/pipelines", &owner, co,
        json!({ "name": "Wholesale", "stages": [{ "name": "Sample sent", "probability": 30 }, { "name": "Won", "kind": "won" }] }))
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "a lost stage is required");
    let r = post(
        &app,
        "/api/v1/pipelines",
        &owner,
        co,
        json!({ "name": "Wholesale", "stages": [
        { "name": "Sample sent", "probability": 30 }, { "name": "Won", "kind": "won", "probability": 5 },
        { "name": "Lost", "kind": "lost" }] }),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let p = r.body;
    let pid = p["id"].as_str().unwrap().to_owned();
    assert_eq!(p["is_default"], false);
    assert_eq!(p["stages"][1]["probability"], 100, "won stages are fixed at 100");
    let r = post(
        &app,
        "/api/v1/pipelines",
        &owner,
        co,
        json!({ "name": "wholesale", "stages": [
        { "name": "A" }, { "name": "W", "kind": "won" }, { "name": "L", "kind": "lost" }] }),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "names are unique ignoring case");

    // A new open stage lands before the closed ones.
    let r = post(
        &app,
        &format!("/api/v1/pipelines/{pid}/stages"),
        &owner,
        co,
        json!({ "name": "Price agreed", "probability": 70 }),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let names: Vec<&str> = r.body["stages"].as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Sample sent", "Price agreed", "Won", "Lost"]);
    let stages = r.body["stages"].as_array().unwrap().clone();
    let (open1, lost) = (stages[0].clone(), stages[3].clone());

    // An opportunity pins its stage.
    let r = post(
        &app,
        "/api/v1/opportunities",
        &alice.token,
        co,
        json!({ "title": "Bulk order", "stage_id": open1["id"] }),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    assert_eq!(r.body["probability"], 30);
    let opp = r.body;
    let r = call(
        &app,
        Method::DELETE,
        &format!("/api/v1/pipeline-stages/{}", open1["id"].as_str().unwrap()),
        &owner,
        co,
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::CONFLICT, "{:?}", r.body);
    let r = call(
        &app,
        Method::DELETE,
        &format!("/api/v1/pipeline-stages/{}", lost["id"].as_str().unwrap()),
        &owner,
        co,
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::CONFLICT, "the only lost stage stays");

    // Changing an open stage's probability updates its open opportunities.
    let r = send(
        &app,
        Method::PATCH,
        &format!("/api/v1/pipeline-stages/{}", open1["id"].as_str().unwrap()),
        &owner,
        co,
        json!({ "version": open1["version"], "probability": 40 }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let o = get(&app, &format!("/api/v1/opportunities/{}", opp["id"].as_str().unwrap()), &alice.token, co).await;
    assert_eq!(o.body["probability"], 40);
    let r = send(
        &app,
        Method::PATCH,
        &format!("/api/v1/pipeline-stages/{}", lost["id"].as_str().unwrap()),
        &owner,
        co,
        json!({ "version": lost["version"], "probability": 10 }),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Reorder must list every stage once.
    let ids: Vec<Value> = stages.iter().map(|s| s["id"].clone()).collect();
    let r = send(
        &app,
        Method::PUT,
        &format!("/api/v1/pipelines/{pid}/stage-order"),
        &owner,
        co,
        json!({ "stage_ids": [ids[1], ids[0], ids[2]] }),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = send(
        &app,
        Method::PUT,
        &format!("/api/v1/pipelines/{pid}/stage-order"),
        &owner,
        co,
        json!({ "stage_ids": [ids[1], ids[0], ids[2], ids[3]] }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["stages"][0]["name"], "Price agreed");

    // Default switching; the default cannot be deactivated or deleted; used pipelines stay.
    let r = send(
        &app,
        Method::PATCH,
        &format!("/api/v1/pipelines/{pid}"),
        &owner,
        co,
        json!({ "version": r.body["version"], "is_default": true }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let all = get(&app, "/api/v1/pipelines", &owner, co).await.body;
    assert_eq!(all.as_array().unwrap().iter().filter(|p| p["is_default"] == true).count(), 1);
    let r = send(
        &app,
        Method::PATCH,
        &format!("/api/v1/pipelines/{pid}"),
        &owner,
        co,
        json!({ "version": r.body["version"], "is_active": false }),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = call(&app, Method::DELETE, &format!("/api/v1/pipelines/{pid}"), &owner, co, None).await;
    assert_eq!(r.status, StatusCode::CONFLICT);
    let old = all.as_array().unwrap().iter().find(|p| p["id"] != pid.as_str()).unwrap();
    let r = call(&app, Method::DELETE, &format!("/api/v1/pipelines/{}", old["id"].as_str().unwrap()), &owner, co, None)
        .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "an unused, non-default pipeline can go");
}
