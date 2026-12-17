//! Phase 7a: no-code modules — fields, formulas, conditional fields,
//! relations, records with validation and scope, and saved views — end to
//! end against PostgreSQL with RLS.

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

#[allow(dead_code)]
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

fn uid(r: &Res) -> String {
    r.body["id"].as_str().unwrap().to_owned()
}

fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

#[tokio::test]
async fn modules_fields_records_and_views() {
    let Some(app) = common::app().await else { return };
    let (_, owner, _) = app.signup(PW).await;
    let co = new_company(&app, &owner).await;
    let emp = join(&app, &owner, co, "employee").await;
    let other = join(&app, &owner, co, "employee").await;

    // --- Modules -----------------------------------------------------------
    let r =
        post(&app, "/api/v1/custom/modules", &emp.token, co, json!({ "name": "Herb", "plural_name": "Herbs" })).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "employees cannot build modules");
    let r = post(
        &app,
        "/api/v1/custom/modules",
        &owner,
        co,
        json!({ "name": "Herb batch", "plural_name": "Herb batches", "icon": "leaf", "color": "#15803D" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    assert_eq!(r.body["key"], "herb_batches");
    assert_eq!(r.body["number_prefix"], "HER");
    assert_eq!(r.body["color"], "#15803d");
    let batches = uid(&r);
    let r = post(&app, "/api/v1/custom/modules", &owner, co, json!({ "name": "Herb", "plural_name": "Herb batches" }))
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(r.body["error"]["details"]["key"].is_string() || r.body.to_string().contains("key"), "{:?}", r.body);
    let r = post(
        &app,
        "/api/v1/custom/modules",
        &owner,
        co,
        json!({ "name": "Supplier", "plural_name": "Suppliers", "number_prefix": "SUP" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let suppliers = uid(&r);

    // --- Fields ------------------------------------------------------------
    let field = |label: &str, t: &str, extra: Value| {
        let mut b = json!({ "label": label, "field_type": t });
        for (k, v) in extra.as_object().unwrap() {
            b[k] = v.clone();
        }
        b
    };
    let add = |module: &str, body: Value| {
        let uri = format!("/api/v1/custom/modules/{module}/fields");
        let owner = owner.clone();
        let app = &app;
        async move { post(app, &uri, &owner, co, body).await }
    };
    let r = add("suppliers", field("Name", "text", json!({ "required": true, "is_unique": true }))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    assert_eq!(r.body["title_field_key"], "name", "the first text field names records");
    let r = add("herb_batches", field("Herb", "text", json!({ "required": true }))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    add(
        "herb_batches",
        field("Quantity (kg)", "number", json!({ "key": "qty", "options": { "decimals": 1, "min": 0 } })),
    )
    .await;
    add("herb_batches", field("Rate", "currency", json!({ "options": { "currency": "inr" } }))).await;
    add("herb_batches", field("Harvested", "date", json!({}))).await;
    add("herb_batches", field("Expires", "date", json!({}))).await;
    let r = add(
        "herb_batches",
        field("Value", "formula", json!({ "options": { "formula": "qty * rate", "decimals": 2 } })),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let r = add(
        "herb_batches",
        field("Shelf life", "formula", json!({ "options": { "formula": "days(harvested, expires)", "decimals": 0 } })),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let r = add("herb_batches", field("Bad", "formula", json!({ "options": { "formula": "herb * 2" } }))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "text cannot be calculated");
    let r = add("herb_batches", field("Bad", "formula", json!({ "options": { "formula": "qty * (" } }))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = add(
        "herb_batches",
        field(
            "Grade",
            "select",
            json!({ "required": true, "options": { "choices": [
        { "label": "Organic", "color": "#15803d" }, { "label": "Conventional" }] } }),
        ),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let r = add(
        "herb_batches",
        field(
            "Certificate no",
            "text",
            json!({ "key": "cert", "required": true, "is_unique": true,
        "options": { "visible_if": { "field": "grade", "op": "eq", "value": "organic" } } }),
        ),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    add("herb_batches", field("Tested", "boolean", json!({}))).await;
    let r = add(
        "herb_batches",
        field("Supplier", "relation", json!({ "options": { "target": "module", "module_id": suppliers } })),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    add("herb_batches", field("Checked by", "user", json!({}))).await;
    let r = add(
        "herb_batches",
        field(
            "Uses",
            "multi_select",
            json!({ "options": { "choices": [
        { "label": "Churna" }, { "label": "Kwath" }, { "label": "Oil" }] } }),
        ),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let fields = r.body["fields"].as_array().unwrap().clone();
    assert_eq!(fields.len(), 13);
    assert_eq!(r.body["layout"][0]["fields"].as_array().unwrap().len(), 13, "new fields join the form");
    let fid = |key: &str| fields.iter().find(|f| f["key"] == key).unwrap()["id"].as_str().unwrap().to_owned();

    // Layout: two sections, every key once.
    let r = get(&app, "/api/v1/custom/modules/herb_batches", &owner, co).await;
    let version = r.body["version"].as_i64().unwrap();
    let r = send(
        &app,
        Method::PATCH,
        "/api/v1/custom/modules/herb_batches",
        &owner,
        co,
        json!({ "version": version,
        "layout": [{ "title": "Batch", "columns": 2, "fields": ["herb", "grade", "cert", "qty", "rate", "value"] },
                   { "title": "Dates", "columns": 1, "fields": ["herb", "harvested"] }] }),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "a key may appear once");
    let r = send(&app, Method::PATCH, "/api/v1/custom/modules/herb_batches", &owner, co, json!({ "version": version,
        "layout": [{ "title": "Batch", "columns": 2, "fields": ["herb", "grade", "cert", "qty", "rate", "value", "supplier", "uses"] },
                   { "title": "Quality", "columns": 1, "fields": ["harvested", "expires", "shelf_life", "tested", "checked_by"] }],
        "title_field_key": "herb" })).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);

    // --- Records -----------------------------------------------------------
    let rec = |module: &str, token: &str, data: Value| {
        let uri = format!("/api/v1/custom/modules/{module}/records");
        let token = token.to_owned();
        let app = &app;
        async move { post(app, &uri, &token, co, json!({ "data": data })).await }
    };
    let r = rec("suppliers", &owner, json!({ "name": "Gir Farms" })).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    assert_eq!(r.body["record"]["key"], "SUP-0001");
    let gir = r.body["record"]["id"].as_str().unwrap().to_owned();
    let r = rec("suppliers", &owner, json!({ "name": "gir farms" })).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "unique ignores case");
    assert!(r.body.to_string().contains("SUP-0001"), "{:?}", r.body);

    let r = rec("herb_batches", &emp.token, json!({ "qty": "abc", "grade": "organic" })).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let s = r.body.to_string();
    assert!(s.contains("data.qty") && s.contains("data.herb") && s.contains("data.cert"), "{s}");
    let r = rec(
        "herb_batches",
        &emp.token,
        json!({
        "herb": "Ashwagandha root", "qty": "12.5", "rate": "340", "harvested": "2026-11-01", "expires": "2027-11-01",
        "grade": "organic", "cert": "NPOP-778", "supplier": gir, "checked_by": emp.user, "uses": ["oil", "churna"],
        "tested": true }),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let a = &r.body["record"];
    assert_eq!(a["key"], "HER-0001");
    assert_eq!(a["title"], "Ashwagandha root");
    assert_eq!(a["data"]["value"], json!(4250));
    assert_eq!(a["data"]["shelf_life"], json!(365));
    assert_eq!(a["data"]["uses"], json!(["churna", "oil"]));
    assert_eq!(r.body["refs"][&gir]["label"], "Gir Farms");
    let ash = a["id"].as_str().unwrap().to_owned();
    let ash_v = a["version"].as_i64().unwrap();

    let r = rec("herb_batches", &emp.token, json!({ "herb": "Tulsi", "grade": "organic", "cert": "npop-778" })).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "certificate numbers are unique");
    let r = rec(
        "herb_batches",
        &emp.token,
        json!({ "herb": "Tulsi", "grade": "conventional", "cert": "X-1", "qty": 3,
        "rate": 90, "supplier": Uuid::new_v4() }),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "links must exist");
    let r = rec(
        "herb_batches",
        &emp.token,
        json!({ "herb": "Tulsi", "grade": "conventional", "cert": "X-1", "qty": 3, "rate": 90 }),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    assert!(r.body["record"]["data"].get("cert").is_none(), "hidden fields keep no value");
    let r =
        rec("herb_batches", &other.token, json!({ "herb": "Brahmi", "grade": "conventional", "qty": 40, "rate": 120 }))
            .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let brahmi = r.body["record"]["id"].as_str().unwrap().to_owned();

    // Scope: employees see their own records; the owner sees all.
    let r = get(&app, "/api/v1/custom/modules/herb_batches/records", &emp.token, co).await;
    assert_eq!(r.body["total"], 2, "{:?}", r.body);
    let r = get(&app, &format!("/api/v1/custom/records/{brahmi}"), &emp.token, co).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = send(
        &app,
        Method::PATCH,
        &format!("/api/v1/custom/records/{brahmi}"),
        &emp.token,
        co,
        json!({ "version": 1, "data": { "qty": 1 } }),
    )
    .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = get(&app, "/api/v1/custom/modules/herb_batches/records", &owner, co).await;
    assert_eq!(r.body["total"], 3);

    // Search, filters and sorting.
    let r = get(&app, "/api/v1/custom/modules/herb_batches/records?q=npop", &owner, co).await;
    assert_eq!(r.body["total"], 1);
    let f = enc(&json!([{ "field": "value", "op": "gte", "value": 1000 }]).to_string());
    let r =
        get(&app, &format!("/api/v1/custom/modules/herb_batches/records?filters={f}&sort=value&dir=asc"), &owner, co)
            .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let titles: Vec<&str> = r.body["data"].as_array().unwrap().iter().map(|x| x["title"].as_str().unwrap()).collect();
    assert_eq!(titles, vec!["Ashwagandha root", "Brahmi"]);
    let f = enc(&json!([{ "field": "uses", "op": "contains", "value": "oil" }, { "field": "grade", "op": "in", "value": ["organic"] }]).to_string());
    let r = get(&app, &format!("/api/v1/custom/modules/herb_batches/records?filters={f}"), &owner, co).await;
    assert_eq!(r.body["total"], 1);
    let f = enc(&json!([{ "field": "tested", "op": "eq", "value": true }]).to_string());
    let r = get(&app, &format!("/api/v1/custom/modules/herb_batches/records?filters={f}"), &owner, co).await;
    assert_eq!(r.body["total"], 1);
    let f = enc(&json!([{ "field": "nope", "op": "eq", "value": 1 }]).to_string());
    let r = get(&app, &format!("/api/v1/custom/modules/herb_batches/records?filters={f}"), &owner, co).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Editing: patch merges, formulas follow, stale versions conflict.
    let r = send(
        &app,
        Method::PATCH,
        &format!("/api/v1/custom/records/{ash}"),
        &emp.token,
        co,
        json!({ "version": ash_v, "data": { "qty": 10 } }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["record"]["data"]["value"], json!(3400));
    assert_eq!(r.body["record"]["data"]["cert"], "NPOP-778");
    let r = send(
        &app,
        Method::PATCH,
        &format!("/api/v1/custom/records/{ash}"),
        &emp.token,
        co,
        json!({ "version": ash_v, "data": { "qty": 11 } }),
    )
    .await;
    assert_eq!(r.status, StatusCode::CONFLICT);

    // Related records show on the supplier.
    let r = get(&app, &format!("/api/v1/custom/records/{gir}"), &owner, co).await;
    assert_eq!(r.body["related"][0]["module_key"], "herb_batches");
    assert_eq!(r.body["related"][0]["total"], 1);

    // Changing a formula recomputes every record.
    let r = send(
        &app,
        Method::PATCH,
        &format!("/api/v1/custom/fields/{}", fid("value")),
        &owner,
        co,
        json!({ "version": 1, "options": { "formula": "round(qty * rate * 1.05)", "decimals": 0 } }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let r = get(&app, &format!("/api/v1/custom/records/{ash}"), &owner, co).await;
    assert_eq!(r.body["record"]["data"]["value"], json!(3570));
    // A formula cannot loop back on itself.
    let r = add("herb_batches", field("Double", "formula", json!({ "options": { "formula": "value * 2" } }))).await;
    assert_eq!(r.status, StatusCode::CREATED);
    let double = r.body["fields"].as_array().unwrap().iter().find(|f| f["key"] == "double").unwrap().clone();
    let r = send(
        &app,
        Method::PATCH,
        &format!("/api/v1/custom/fields/{}", fid("value")),
        &owner,
        co,
        json!({ "version": 2, "options": { "formula": "double + 1" } }),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{:?}", r.body);

    // Archiving: refused while a formula uses the field; values come back on restore.
    let r = post(&app, &format!("/api/v1/custom/fields/{}/archive", fid("qty")), &owner, co, json!({})).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = post(&app, &format!("/api/v1/custom/fields/{}/archive", fid("tested")), &owner, co, json!({})).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert!(!r.body["layout"].to_string().contains("\"tested\""));
    let r = get(&app, "/api/v1/custom/modules/herb_batches", &emp.token, co).await;
    assert!(
        r.body["fields"].as_array().unwrap().iter().all(|f| f["key"] != "tested"),
        "archived fields are hidden from users"
    );
    let r = send(&app, Method::DELETE, &format!("/api/v1/custom/fields/{}", fid("qty")), &owner, co, json!({})).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "only archived fields can be deleted");
    let r = post(&app, &format!("/api/v1/custom/fields/{}/restore", fid("tested")), &owner, co, json!({})).await;
    assert_eq!(r.status, StatusCode::OK);
    let r = get(&app, &format!("/api/v1/custom/records/{ash}"), &owner, co).await;
    assert_eq!(r.body["record"]["data"]["tested"], json!(true));
    // Unique can't be switched on while values repeat.
    rec("herb_batches", &owner, json!({ "herb": "Brahmi", "grade": "conventional" })).await;
    let r = send(
        &app,
        Method::PATCH,
        &format!("/api/v1/custom/fields/{}", fid("herb")),
        &owner,
        co,
        json!({ "version": 1, "is_unique": true }),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{:?}", r.body);
    let _ = double;

    // --- Views -------------------------------------------------------------
    let cfg = json!({ "columns": ["number", "herb", "grade", "value", "nope"], "filters": [], "sort": { "field": "value", "dir": "desc" },
        "formatting": [{ "field": "value", "op": "gt", "value": 3000, "tone": "green", "whole_row": false }] });
    let r = post(
        &app,
        "/api/v1/custom/modules/herb_batches/views",
        &emp.token,
        co,
        json!({ "name": "High value", "config": cfg }),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "unknown columns are refused");
    let mut cfg = cfg;
    cfg["columns"] = json!(["number", "herb", "grade", "value"]);
    let r = post(
        &app,
        "/api/v1/custom/modules/herb_batches/views",
        &emp.token,
        co,
        json!({ "name": "High value", "config": cfg, "is_shared": true }),
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "employees cannot share views");
    let r = post(
        &app,
        "/api/v1/custom/modules/herb_batches/views",
        &emp.token,
        co,
        json!({ "name": "High value", "config": cfg }),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let view = uid(&r);
    let r = get(&app, "/api/v1/custom/modules/herb_batches/views", &other.token, co).await;
    assert_eq!(r.body["data"].as_array().unwrap().len(), 0, "private views stay private");
    let r = post(&app, "/api/v1/custom/modules/herb_batches/views", &owner, co,
        json!({ "name": "Organic", "is_shared": true, "config": { "filters": [{ "field": "grade", "op": "eq", "value": "organic" }] } })).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let r = get(&app, "/api/v1/custom/modules/herb_batches/views", &other.token, co).await;
    assert_eq!(r.body["data"][0]["name"], "Organic");
    assert_eq!(r.body["data"][0]["can_edit"], false);
    let r = send(&app, Method::DELETE, &format!("/api/v1/custom/views/{view}"), &other.token, co, json!({})).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = send(&app, Method::DELETE, &format!("/api/v1/custom/views/{view}"), &emp.token, co, json!({})).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);

    // --- Delete and switch off --------------------------------------------
    let r = send(&app, Method::DELETE, &format!("/api/v1/custom/records/{ash}"), &emp.token, co, json!({})).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "employees cannot delete records");
    let r = send(&app, Method::DELETE, &format!("/api/v1/custom/records/{ash}"), &owner, co, json!({})).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    let r = send(&app, Method::DELETE, &format!("/api/v1/custom/modules/{suppliers}"), &owner, co, json!({})).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "a module others link to can't be deleted");
    let r = get(&app, "/api/v1/custom/modules/herb_batches", &owner, co).await;
    let v = r.body["version"].as_i64().unwrap();
    let r = send(
        &app,
        Method::PATCH,
        "/api/v1/custom/modules/herb_batches",
        &owner,
        co,
        json!({ "version": v, "is_active": false }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK);
    let r = get(&app, "/api/v1/custom/modules", &emp.token, co).await;
    assert_eq!(r.body["data"].as_array().unwrap().len(), 1, "switched-off modules are hidden");
    let r = get(&app, "/api/v1/custom/modules/herb_batches", &emp.token, co).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let _ = batches;

    // Another company sees none of it.
    let (_, stranger, _) = app.signup(PW).await;
    let co2 = new_company(&app, &stranger).await;
    let r = get(&app, "/api/v1/custom/modules", &stranger, co2).await;
    assert_eq!(r.body["data"].as_array().unwrap().len(), 0);
    let r = get(&app, &format!("/api/v1/custom/records/{gir}"), &stranger, co2).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}
