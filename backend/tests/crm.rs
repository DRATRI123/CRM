//! Phase 5: leads, customers, contacts, addresses, timeline and segments —
//! end to end against PostgreSQL with RLS, including scope filtering.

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

fn ids(page: &Value) -> Vec<String> {
    page["data"].as_array().unwrap().iter().map(|l| l["id"].as_str().unwrap().to_owned()).collect()
}

#[tokio::test]
async fn leads_scope_assignment_scoring_and_duplicates() {
    let Some(app) = common::app().await else { return };
    let (_, owner, _) = app.signup(PW).await;
    let co = new_company(&app, &owner).await;
    let manager = join(&app, &owner, co, "manager").await;
    let alice = join(&app, &owner, co, "employee").await;
    let bob = join(&app, &owner, co, "employee").await;
    reports_to(&app, &owner, co, &alice.membership, &manager.membership).await;

    let sources = get(&app, "/api/v1/lead-sources", &alice.token, co).await;
    assert_eq!(sources.body.as_array().unwrap().len(), 6, "default sources seeded");
    let referral = sources.body.as_array().unwrap()[1]["id"].clone();

    // Alice captures a lead.
    let r = post(
        &app,
        "/api/v1/leads",
        &alice.token,
        co,
        json!({ "full_name": "Dr. Meera Joshi", "company_name": "Joshi Clinic", "email": "Meera@JoshiClinic.in",
                "phone": "+91 98250 11111", "source_id": referral, "estimated_value": "1,50,000", "tags": ["Clinic", "vip"] }),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let lead = r.body["id"].as_str().unwrap().to_owned();
    assert_eq!(r.body["email"], "meera@joshiclinic.in");
    assert_eq!(r.body["estimated_value"], "150000.00");
    assert_eq!(r.body["currency"], "INR");
    assert_eq!(r.body["owner_user_id"], alice.user.as_str());
    assert_eq!(r.body["score"], 35, "email + phone + company + value");
    assert_eq!(r.body["can_assign"], false);

    // Scope: Bob (own) cannot see it, the manager (team) and owner can.
    let page = get(&app, "/api/v1/leads", &bob.token, co).await;
    assert_eq!(page.status, StatusCode::OK);
    assert_eq!(page.body["total"], 0);
    assert_eq!(get(&app, &format!("/api/v1/leads/{lead}"), &bob.token, co).await.status, StatusCode::FORBIDDEN);
    assert_eq!(ids(&get(&app, "/api/v1/leads", &manager.token, co).await.body), vec![lead.clone()]);
    assert_eq!(get(&app, "/api/v1/leads", &owner, co).await.body["total"], 1);

    // Duplicate detection: same phone in another format → 409, visible as a match Bob cannot open.
    let dup =
        post(&app, "/api/v1/leads", &bob.token, co, json!({ "full_name": "Meera", "phone": "098250-11111" })).await;
    assert_eq!(dup.status, StatusCode::CONFLICT);
    let matches = get(&app, "/api/v1/crm/duplicates?phone=9825011111", &bob.token, co).await;
    assert_eq!(matches.status, StatusCode::OK);
    let m = &matches.body.as_array().unwrap()[0];
    assert_eq!(m["id"], lead.as_str());
    assert_eq!(m["matched_on"], "phone");
    assert_eq!(m["can_open"], false);
    let anyway = post(
        &app,
        "/api/v1/leads",
        &bob.token,
        co,
        json!({ "full_name": "Meera", "phone": "098250-11111", "allow_duplicate": true }),
    )
    .await;
    assert_eq!(anyway.status, StatusCode::CREATED);
    let bobs = anyway.body["id"].as_str().unwrap().to_owned();

    // Employees cannot create leads for others; managers cannot assign outside their team.
    let r = post(&app, "/api/v1/leads", &alice.token, co, json!({ "full_name": "X", "owner_user_id": bob.user })).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let v = get(&app, &format!("/api/v1/leads/{lead}"), &manager.token, co).await.body["version"].clone();
    let r = post(
        &app,
        &format!("/api/v1/leads/{lead}/assign"),
        &manager.token,
        co,
        json!({ "version": v, "owner_user_id": bob.user }),
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "Bob is not in the manager's team");

    // Logging a call raises the score; editing with a stale version fails.
    let r = post(
        &app,
        "/api/v1/crm/activities",
        &alice.token,
        co,
        json!({ "lead_id": lead, "kind": "call", "body": "Interested in Panchakarma packages" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let call_id = r.body["id"].as_str().unwrap().to_owned();
    let l = get(&app, &format!("/api/v1/leads/{lead}"), &alice.token, co).await.body;
    assert_eq!(l["score"], 50, "35 + one interaction + recent");
    assert_eq!(l["version"], v, "a new activity does not change the version");
    let r = send(
        &app,
        Method::PATCH,
        &format!("/api/v1/leads/{lead}"),
        &alice.token,
        co,
        json!({ "version": l["version"], "status": "qualified" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["score"], 80);
    let stale = send(
        &app,
        Method::PATCH,
        &format!("/api/v1/leads/{lead}"),
        &alice.token,
        co,
        json!({ "version": l["version"], "title": "Founder" }),
    )
    .await;
    assert_eq!(stale.status, StatusCode::CONFLICT);
    let bad = send(
        &app,
        Method::PATCH,
        &format!("/api/v1/leads/{lead}"),
        &alice.token,
        co,
        json!({ "version": r.body["version"], "status": "converted" }),
    )
    .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Only the author edits a note; Bob cannot even read the timeline.
    let r = send(
        &app,
        Method::PATCH,
        &format!("/api/v1/crm/activities/{call_id}"),
        &manager.token,
        co,
        json!({ "version": 1, "body": "edited" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let tl = get(&app, &format!("/api/v1/crm/timeline?lead_id={lead}"), &bob.token, co).await;
    assert_eq!(tl.status, StatusCode::FORBIDDEN);
    let tl = get(&app, &format!("/api/v1/crm/timeline?lead_id={lead}"), &manager.token, co).await;
    let events: Vec<&str> = tl.body.as_array().unwrap().iter().map(|a| a["event"].as_str().unwrap_or("-")).collect();
    assert_eq!(events, vec!["status_changed", "-", "created"]);

    // Filters, search and paging (owner sees both).
    let r = get(&app, "/api/v1/leads?q=joshi&sort=score", &owner, co).await;
    assert_eq!(ids(&r.body), vec![lead.clone()]);
    let r = get(&app, "/api/v1/leads?status=qualified", &owner, co).await;
    assert_eq!(r.body["total"], 1);
    let r = get(&app, "/api/v1/leads?tag=VIP", &owner, co).await;
    assert_eq!(r.body["total"], 1);
    let r = get(&app, &format!("/api/v1/leads?owner={}&per_page=1", bob.user), &owner, co).await;
    assert_eq!(ids(&r.body), vec![bobs.clone()]);
    let r = get(&app, "/api/v1/leads?per_page=1&page=2&status=all", &owner, co).await;
    assert_eq!((r.body["total"].as_i64(), r.body["data"].as_array().unwrap().len()), (Some(2), 1));
    let r = get(&app, "/api/v1/leads?q=50%25", &owner, co).await;
    assert_eq!(r.body["total"], 0, "wildcards are escaped");

    // The manager takes Alice's lead (within team) → Alice loses sight of it.
    let v = get(&app, &format!("/api/v1/leads/{lead}"), &manager.token, co).await.body["version"].clone();
    let r = post(
        &app,
        &format!("/api/v1/leads/{lead}/assign"),
        &manager.token,
        co,
        json!({ "version": v, "owner_user_id": manager.user }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(get(&app, &format!("/api/v1/leads/{lead}"), &alice.token, co).await.status, StatusCode::FORBIDDEN);

    // Employees cannot delete; the owner can.
    assert_eq!(
        call(&app, Method::DELETE, &format!("/api/v1/leads/{bobs}"), &bob.token, co, None).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(&app, Method::DELETE, &format!("/api/v1/leads/{bobs}"), &owner, co, None).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(get(&app, "/api/v1/leads?status=all", &owner, co).await.body["total"], 1);

    // Summary is scoped too.
    let s = get(&app, "/api/v1/crm/summary", &bob.token, co).await;
    assert_eq!(s.body["open_leads"], 0);
    let s = get(&app, "/api/v1/crm/summary", &owner, co).await;
    assert_eq!(s.body["open_leads"], 1);
    assert_eq!(s.body["open_pipeline_value"], "150000.00");

    // Another company never sees any of it.
    let (_, stranger, _) = app.signup(PW).await;
    let other = new_company(&app, &stranger).await;
    assert_eq!(get(&app, "/api/v1/leads?status=all", &stranger, other).await.body["total"], 0);
    assert_eq!(get(&app, &format!("/api/v1/leads/{lead}"), &stranger, other).await.status, StatusCode::NOT_FOUND);
    assert_eq!(get(&app, "/api/v1/leads", &stranger, co).await.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn lead_conversion_carries_history_to_the_customer() {
    let Some(app) = common::app().await else { return };
    let (_, owner, _) = app.signup(PW).await;
    let co = new_company(&app, &owner).await;

    let r = post(
        &app,
        "/api/v1/leads",
        &owner,
        co,
        json!({ "full_name": "Ravi Shah", "title": "Purchase head", "company_name": "Shah Pharma",
                "email": "ravi@shahpharma.in", "tags": ["wholesale"],
                "address": { "line1": "12 Ring Road", "city": "Surat", "country": "IN" } }),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let lead = r.body["id"].as_str().unwrap().to_owned();
    let r = post(
        &app,
        "/api/v1/crm/activities",
        &owner,
        co,
        json!({ "lead_id": lead, "kind": "meeting", "body": "Visited the factory" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED);

    let v = get(&app, &format!("/api/v1/leads/{lead}"), &owner, co).await.body["version"].clone();
    let r = post(&app, &format!("/api/v1/leads/{lead}/convert"), &owner, co, json!({ "version": v })).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["created"], true);
    let customer = r.body["customer_id"].as_str().unwrap().to_owned();

    let c = get(&app, &format!("/api/v1/customers/{customer}"), &owner, co).await;
    assert_eq!(c.status, StatusCode::OK);
    assert_eq!(c.body["kind"], "business");
    assert_eq!(c.body["display_name"], "Shah Pharma");
    assert_eq!(c.body["tags"], json!(["wholesale"]));
    assert_eq!(c.body["lead_id"], lead.as_str());
    assert_eq!(c.body["contacts"][0]["full_name"], "Ravi Shah");
    assert_eq!(c.body["contacts"][0]["is_primary"], true);
    assert_eq!(c.body["addresses"][0]["address"]["city"], "Surat");
    assert_eq!(c.body["city"], "Surat");
    assert_eq!(c.body["leads"][0]["id"], lead.as_str());

    // The lead is closed for edits; its history shows on the customer.
    let l = get(&app, &format!("/api/v1/leads/{lead}"), &owner, co).await.body;
    assert_eq!(
        (l["status"].as_str(), l["score"].as_i64(), l["can_edit"].as_bool()),
        (Some("converted"), Some(100), Some(false))
    );
    let r = send(
        &app,
        Method::PATCH,
        &format!("/api/v1/leads/{lead}"),
        &owner,
        co,
        json!({ "version": l["version"], "title": "CEO" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::CONFLICT);
    let again =
        post(&app, &format!("/api/v1/leads/{lead}/convert"), &owner, co, json!({ "version": l["version"] })).await;
    assert_eq!(again.status, StatusCode::CONFLICT);
    let tl = get(&app, &format!("/api/v1/crm/timeline?customer_id={customer}"), &owner, co).await;
    let bodies: Vec<&str> = tl.body.as_array().unwrap().iter().map(|a| a["body"].as_str().unwrap()).collect();
    assert!(bodies.contains(&"Visited the factory"), "{bodies:?}");
    assert!(tl.body.as_array().unwrap().iter().any(|a| a["event"] == "created_from_lead"));
    let r =
        post(&app, "/api/v1/crm/activities", &owner, co, json!({ "lead_id": lead, "kind": "note", "body": "late" }))
            .await;
    assert_eq!(r.status, StatusCode::CONFLICT);

    // A converted lead no longer counts as a duplicate, but the customer (via its contact) does.
    let d = get(&app, "/api/v1/crm/duplicates?email=RAVI@shahpharma.in", &owner, co).await;
    let d = d.body.as_array().unwrap();
    assert_eq!(d.len(), 1);
    assert_eq!((d[0]["kind"].as_str(), d[0]["matched_on"].as_str()), (Some("customer"), Some("contact")));

    // A second lead from the same business merges into the existing customer.
    let r = post(
        &app,
        "/api/v1/leads",
        &owner,
        co,
        json!({ "full_name": "Nita Shah", "company_name": "Shah Pharma", "email": "nita@shahpharma.in", "tags": ["export"] }),
    )
    .await;
    let second = r.body["id"].as_str().unwrap().to_owned();
    let r = post(
        &app,
        &format!("/api/v1/leads/{second}/convert"),
        &owner,
        co,
        json!({ "version": r.body["version"], "customer_id": customer }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["created"], false);
    let c = get(&app, &format!("/api/v1/customers/{customer}"), &owner, co).await.body;
    assert_eq!(c["contacts"].as_array().unwrap().len(), 2);
    assert_eq!(c["contacts"][0]["full_name"], "Ravi Shah", "the first contact stays primary");
    let mut tags: Vec<String> = serde_json::from_value(c["tags"].clone()).unwrap();
    tags.sort();
    assert_eq!(tags, vec!["export", "wholesale"]);
    assert_eq!(c["leads"].as_array().unwrap().len(), 2);

    let s = get(&app, "/api/v1/crm/summary", &owner, co).await;
    assert_eq!((s.body["converted_last_30_days"].as_i64(), s.body["customers"].as_i64()), (Some(2), Some(1)));
}

#[tokio::test]
async fn customers_contacts_addresses_and_segments() {
    let Some(app) = common::app().await else { return };
    let (_, owner, _) = app.signup(PW).await;
    let co = new_company(&app, &owner).await;
    let emp = join(&app, &owner, co, "employee").await;

    // An employee creates an individual customer with an address.
    let r = post(
        &app,
        "/api/v1/customers",
        &emp.token,
        co,
        json!({ "kind": "individual", "display_name": "Kiran Patel", "phone": "+91 99090 22222",
                "tags": ["Vata", "monthly"], "address": { "line1": "4 Lake View", "city": "Vadodara" } }),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let kiran = r.body["id"].as_str().unwrap().to_owned();
    assert_eq!(r.body["addresses"][0]["is_default"], true);
    assert_eq!(r.body["can_delete"], false);

    // The owner creates a business customer with validation along the way.
    let bad = post(&app, "/api/v1/customers", &owner, co, json!({ "kind": "robot", "display_name": "X" })).await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
    let bad = post(
        &app,
        "/api/v1/customers",
        &owner,
        co,
        json!({ "kind": "business", "display_name": "X", "website": "not a site" }),
    )
    .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = post(
        &app,
        "/api/v1/customers",
        &owner,
        co,
        json!({ "kind": "business", "display_name": "Green Leaf Stores", "tax_id": "24aaacg1234f1z5",
                "website": "greenleaf.in", "tags": ["retail", "vata"] }),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let store = r.body["id"].as_str().unwrap().to_owned();
    assert_eq!(r.body["tax_id"], "24AAACG1234F1Z5");

    // Contacts: the first is primary; making another primary moves the flag.
    let r =
        post(&app, &format!("/api/v1/customers/{store}/contacts"), &owner, co, json!({ "full_name": "Asha" })).await;
    assert_eq!(r.status, StatusCode::CREATED);
    assert_eq!(r.body["contacts"][0]["is_primary"], true);
    let r = post(
        &app,
        &format!("/api/v1/customers/{store}/contacts"),
        &owner,
        co,
        json!({ "full_name": "Bhavin", "email": "bhavin@greenleaf.in", "is_primary": true }),
    )
    .await;
    let contacts = r.body["contacts"].as_array().unwrap();
    assert_eq!((contacts[0]["full_name"].as_str(), contacts[0]["is_primary"].as_bool()), (Some("Bhavin"), Some(true)));
    assert_eq!(contacts[1]["is_primary"], false);
    let bhavin = contacts[0]["id"].as_str().unwrap().to_owned();
    let r = call(&app, Method::DELETE, &format!("/api/v1/customers/{store}/contacts/{bhavin}"), &owner, co, None).await;
    assert_eq!(r.body["contacts"][0]["is_primary"], true, "primary passes to the remaining contact");

    // Addresses: two, default moves, required fields enforced.
    let bad = post(
        &app,
        &format!("/api/v1/customers/{store}/addresses"),
        &owner,
        co,
        json!({ "label": "shipping", "address": { "city": "Surat" } }),
    )
    .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = post(
        &app,
        &format!("/api/v1/customers/{store}/addresses"),
        &owner,
        co,
        json!({ "label": "office", "address": { "line1": "Ring Road", "city": "Surat" } }),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED);
    let r = post(
        &app,
        &format!("/api/v1/customers/{store}/addresses"),
        &owner,
        co,
        json!({ "label": "shipping", "address": { "line1": "GIDC", "city": "Ankleshwar" }, "is_default": true }),
    )
    .await;
    let addrs = r.body["addresses"].as_array().unwrap();
    assert_eq!((addrs[0]["label"].as_str(), addrs[0]["is_default"].as_bool()), (Some("shipping"), Some(true)));
    assert_eq!(addrs[1]["is_default"], false);

    // The employee may not edit the owner's customer or manage segments.
    let v = get(&app, &format!("/api/v1/customers/{store}"), &owner, co).await.body["version"].clone();
    let r = send(
        &app,
        Method::PATCH,
        &format!("/api/v1/customers/{store}"),
        &emp.token,
        co,
        json!({ "version": v, "status": "inactive" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let seg = json!({ "name": "Vata regulars", "criteria": { "tags_any": ["VATA"] } });
    assert_eq!(post(&app, "/api/v1/segments", &emp.token, co, seg.clone()).await.status, StatusCode::FORBIDDEN);

    // Segments are evaluated live and within the viewer's scope.
    let r = post(&app, "/api/v1/segments", &owner, co, seg).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let vata = r.body["id"].as_str().unwrap().to_owned();
    assert_eq!(r.body["customer_count"], 2);
    let r = post(
        &app,
        "/api/v1/segments",
        &owner,
        co,
        json!({ "name": "Vadodara individuals", "criteria": { "kind": "individual", "city": "vadodara" } }),
    )
    .await;
    assert_eq!(r.body["customer_count"], 1);
    let bad = post(&app, "/api/v1/segments", &owner, co, json!({ "name": "Empty", "criteria": {} })).await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
    let segs = get(&app, "/api/v1/segments", &emp.token, co).await;
    let counts: Vec<i64> =
        segs.body.as_array().unwrap().iter().map(|s| s["customer_count"].as_i64().unwrap()).collect();
    assert_eq!(counts, vec![1, 1], "the employee only counts their own customer");
    let r = get(&app, &format!("/api/v1/customers?segment_id={vata}"), &owner, co).await;
    assert_eq!(r.body["total"], 2);
    let r = get(&app, &format!("/api/v1/customers?segment_id={vata}"), &emp.token, co).await;
    assert_eq!(ids(&r.body), vec![kiran.clone()]);

    // Deactivate the store: it leaves the default list and the segment's active view.
    let r = send(
        &app,
        Method::PATCH,
        &format!("/api/v1/customers/{store}"),
        &owner,
        co,
        json!({ "version": v, "status": "inactive", "industry": "Retail" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(get(&app, "/api/v1/customers", &owner, co).await.body["total"], 1);
    assert_eq!(get(&app, "/api/v1/customers?status=all&q=green", &owner, co).await.body["total"], 1);
    assert_eq!(get(&app, "/api/v1/customers?q=asha&status=all", &owner, co).await.body["total"], 1, "contact search");

    // Notes on a customer update its last activity; only the author may edit.
    let r = post(
        &app,
        "/api/v1/crm/activities",
        &emp.token,
        co,
        json!({ "customer_id": kiran, "kind": "note", "body": "Prefers evening calls" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED);
    let note = r.body["id"].as_str().unwrap().to_owned();
    assert_eq!(r.body["can_edit"], true);
    let c = get(&app, &format!("/api/v1/customers/{kiran}"), &emp.token, co).await.body;
    assert!(c["last_activity_at"].is_string());
    let r = send(
        &app,
        Method::PATCH,
        &format!("/api/v1/crm/activities/{note}"),
        &emp.token,
        co,
        json!({ "version": 1, "body": "Prefers evening calls after 7 pm" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["edited"], true);
    let tl = get(&app, &format!("/api/v1/crm/timeline?customer_id={kiran}"), &owner, co).await;
    let entry = tl.body.as_array().unwrap().iter().find(|a| a["id"] == note.as_str()).unwrap().clone();
    assert_eq!((entry["can_edit"].as_bool(), entry["can_delete"].as_bool()), (Some(false), Some(true)));

    // Tags endpoint and ownership transfer.
    let tags = get(&app, "/api/v1/crm/tags", &emp.token, co).await;
    assert!(tags.body.as_array().unwrap().iter().any(|t| t == "monthly"));
    let v = get(&app, &format!("/api/v1/customers/{kiran}"), &owner, co).await.body["version"].clone();
    let r = post(
        &app,
        &format!("/api/v1/customers/{kiran}/assign"),
        &owner,
        co,
        json!({ "version": v, "owner_user_id": Uuid::new_v4() }),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "not a member");

    // Deleting needs crm.customers.delete.
    assert_eq!(
        call(&app, Method::DELETE, &format!("/api/v1/customers/{kiran}"), &emp.token, co, None).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(&app, Method::DELETE, &format!("/api/v1/customers/{kiran}"), &owner, co, None).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(get(&app, &format!("/api/v1/customers/{kiran}"), &owner, co).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn lead_sources_are_managed_safely() {
    let Some(app) = common::app().await else { return };
    let (_, owner, _) = app.signup(PW).await;
    let co = new_company(&app, &owner).await;
    let emp = join(&app, &owner, co, "employee").await;

    assert_eq!(
        post(&app, "/api/v1/lead-sources", &emp.token, co, json!({ "name": "Expo" })).await.status,
        StatusCode::FORBIDDEN
    );
    let r = post(&app, "/api/v1/lead-sources", &owner, co, json!({ "name": "Ayurveda Expo" })).await;
    assert_eq!(r.status, StatusCode::CREATED);
    let expo = r.body["id"].as_str().unwrap().to_owned();
    let dup = post(&app, "/api/v1/lead-sources", &owner, co, json!({ "name": "ayurveda expo" })).await;
    assert_eq!(dup.status, StatusCode::UNPROCESSABLE_ENTITY);

    let r = post(&app, "/api/v1/leads", &emp.token, co, json!({ "full_name": "Visitor", "source_id": expo })).await;
    assert_eq!(r.status, StatusCode::CREATED);
    let r = call(&app, Method::DELETE, &format!("/api/v1/lead-sources/{expo}"), &owner, co, None).await;
    assert_eq!(r.status, StatusCode::CONFLICT, "in use");
    let r = send(
        &app,
        Method::PATCH,
        &format!("/api/v1/lead-sources/{expo}"),
        &owner,
        co,
        json!({ "name": "Ayurveda Expo 2027", "is_active": false }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["lead_count"], 1);
    let r =
        post(&app, "/api/v1/leads", &emp.token, co, json!({ "full_name": "Late visitor", "source_id": expo })).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "inactive sources are not offered");

    let r = post(&app, "/api/v1/lead-sources", &owner, co, json!({ "name": "Temporary" })).await;
    let tmp = r.body["id"].as_str().unwrap().to_owned();
    let r = call(&app, Method::DELETE, &format!("/api/v1/lead-sources/{tmp}"), &owner, co, None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
}
