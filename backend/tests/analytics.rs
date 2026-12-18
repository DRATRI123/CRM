//! Analytics & dashboards end to end: every number must reconcile with the
//! source tables, scoped to what the viewer may see.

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
async fn post(app: &TestApp, uri: &str, token: &str, company: Uuid, body: Value) -> Res {
    call(app, Method::POST, uri, token, company, Some(body)).await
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
    user: Uuid,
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
    let user: Uuid = sqlx::query_scalar("SELECT id FROM users WHERE email = $1")
        .bind(email.to_lowercase())
        .fetch_one(&app.db.owner)
        .await
        .unwrap();
    Person { token, user }
}

async fn lead(app: &TestApp, token: &str, co: Uuid, name: &str, value: Option<&str>) -> Uuid {
    let mut body = json!({ "full_name": name });
    if let Some(v) = value {
        body["estimated_value"] = json!(v);
    }
    let r = post(app, "/api/v1/leads", token, co, body).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    r.body["id"].as_str().unwrap().parse().unwrap()
}

async fn q(app: &TestApp, token: &str, co: Uuid, spec: Value) -> Value {
    let r = post(app, "/api/v1/analytics/query", token, co, spec).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    r.body
}

async fn scalar(app: &TestApp, sql: &str, co: Uuid) -> String {
    sqlx::query_scalar::<_, Option<String>>(sql).bind(co).fetch_one(&app.db.owner).await.unwrap().unwrap_or_default()
}

fn num(v: &Value) -> f64 {
    v.as_str().unwrap_or("0").parse().unwrap()
}

#[tokio::test]
async fn numbers_reconcile_with_source_tables_within_scope() {
    let Some(app) = common::app().await else { return };
    let (_, owner, _) = app.signup(PW).await;
    let co = new_company(&app, &owner).await;
    let emp = join(&app, &owner, co, "employee").await;
    let db = &app.db.owner;

    // Leads: three by the owner, two by the employee, values in rupees.
    let a = lead(&app, &owner, co, "Dr. Meera Joshi", Some("1,20,000")).await;
    let b = lead(&app, &owner, co, "Vaidya Kulkarni", Some("45000.50")).await;
    let _c = lead(&app, &owner, co, "Arogya Stores", None).await;
    let d = lead(&app, &emp.token, co, "Neem Naturals", Some("30000")).await;
    let _e = lead(&app, &emp.token, co, "Tulsi Clinic", None).await;
    // Spread them over time: two 40 days ago, one 4 months ago; one qualified.
    sqlx::query("UPDATE leads SET created_at = now() - interval '40 days' WHERE id = ANY($1)")
        .bind(vec![a, d])
        .execute(db)
        .await
        .unwrap();
    sqlx::query("UPDATE leads SET created_at = now() - interval '4 months' WHERE id = $1")
        .bind(b)
        .execute(db)
        .await
        .unwrap();
    sqlx::query("UPDATE leads SET status = 'qualified' WHERE id = $1").bind(a).execute(db).await.unwrap();

    // All-time count and money total match the table.
    let all = q(&app, &owner, co, json!({ "source": "leads", "range": { "preset": "all_time" } })).await;
    let sql_count =
        scalar(&app, "SELECT count(*)::text FROM leads WHERE company_id = $1 AND deleted_at IS NULL", co).await;
    assert_eq!(all["total"], json!(sql_count));
    assert_eq!(all["total"], "5");
    let value =
        q(&app, &owner, co, json!({ "source": "leads", "measure": "value", "range": { "preset": "all_time" } })).await;
    let sql_value = scalar(
        &app,
        "SELECT coalesce(sum(estimated_value), 0)::numeric(16,2)::text FROM leads l JOIN companies c ON c.id = l.company_id
          WHERE l.company_id = $1 AND l.deleted_at IS NULL AND l.currency = c.currency",
        co,
    )
    .await;
    assert_eq!(value["total"], json!(sql_value));
    assert_eq!(value["total"], "195000.50");
    assert_eq!(value["kind"], "money");
    assert_eq!(value["currency"], "INR");

    // Grouped by status: each bucket equals the table and they add up to the total.
    let by_status =
        q(&app, &owner, co, json!({ "source": "leads", "range": { "preset": "all_time" }, "group_by": "status" }))
            .await;
    let points = by_status["points"].as_array().unwrap();
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT status, count(*) FROM leads WHERE company_id = $1 AND deleted_at IS NULL GROUP BY 1 ORDER BY 2 DESC, 1",
    )
    .bind(co)
    .fetch_all(db)
    .await
    .unwrap();
    assert_eq!(points.len(), rows.len());
    for (status, n) in &rows {
        let p = points.iter().find(|p| p["key"] == status.as_str()).unwrap();
        assert_eq!(p["value"], json!(n.to_string()));
    }
    assert_eq!(points.iter().map(|p| num(&p["value"])).sum::<f64>(), 5.0);

    // Limit folds the rest into "other" exactly.
    let top = q(
        &app,
        &owner,
        co,
        json!({ "source": "leads", "measure": "value", "range": { "preset": "all_time" }, "group_by": "owner", "limit": 1 }),
    )
    .await;
    assert_eq!(top["points"].as_array().unwrap().len(), 1);
    assert_eq!(num(&top["points"][0]["value"]) + num(&top["other"]), 195000.50);

    // Monthly series over the last 12 months: 12 buckets, sum equals the in-range count.
    let monthly =
        q(&app, &owner, co, json!({ "source": "leads", "range": { "preset": "last_12_months" }, "group_by": "month" }))
            .await;
    let pts = monthly["points"].as_array().unwrap();
    assert_eq!(pts.len(), 12);
    assert_eq!(pts.iter().map(|p| num(&p["value"])).sum::<f64>(), 5.0);
    assert!(pts.iter().all(|p| p["key"].as_str().unwrap().ends_with("-01")));

    // Previous-period comparison.
    let cmp =
        q(&app, &owner, co, json!({ "source": "leads", "range": { "preset": "last_30_days" }, "compare": true })).await;
    assert_eq!(cmp["total"], "2");
    assert_eq!(cmp["previous"], "2", "the two leads moved 40 days back fall in the previous 30 days");

    // The employee sees only their own leads, in every view.
    let mine = q(&app, &emp.token, co, json!({ "source": "leads", "range": { "preset": "all_time" } })).await;
    let sql_mine = sqlx::query_scalar::<_, i64>(
        "SELECT count(*) FROM leads WHERE company_id = $1 AND owner_user_id = $2 AND deleted_at IS NULL",
    )
    .bind(co)
    .bind(emp.user)
    .fetch_one(db)
    .await
    .unwrap();
    assert_eq!(mine["total"], json!(sql_mine.to_string()));
    assert_eq!(mine["total"], "2");
    let me = q(
        &app,
        &owner,
        co,
        json!({ "source": "leads", "range": { "preset": "all_time" }, "filters": [{ "dim": "owner", "value": "me" }] }),
    )
    .await;
    assert_eq!(me["total"], "3");

    // Drill-down returns exactly the records behind a bucket, and their values add up.
    let drill = post(
        &app,
        "/api/v1/analytics/drill",
        &owner,
        co,
        json!({ "spec": { "source": "leads", "measure": "value", "range": { "preset": "all_time" }, "group_by": "status" },
                "bucket": "new" }),
    )
    .await;
    assert_eq!(drill.status, StatusCode::OK, "{:?}", drill.body);
    assert_eq!(drill.body["record"], "lead");
    let new_value = scalar(
        &app,
        "SELECT coalesce(sum(estimated_value), 0)::numeric(16,2)::text FROM leads
          WHERE company_id = $1 AND status = 'new' AND deleted_at IS NULL AND currency = 'INR'",
        co,
    )
    .await;
    let drilled: f64 = drill.body["data"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|r| r["value"].as_str())
        .map(|v| v.parse::<f64>().unwrap())
        .sum();
    assert_eq!(format!("{drilled:.2}"), new_value);
    let month_drill = post(
        &app,
        "/api/v1/analytics/drill",
        &owner,
        co,
        json!({ "spec": { "source": "leads", "range": { "preset": "last_12_months" }, "group_by": "month" },
                "bucket": pts.iter().find(|p| num(&p["value"]) > 0.0).unwrap()["key"] }),
    )
    .await;
    assert_eq!(
        month_drill.body["total"],
        json!(num(&pts.iter().find(|p| num(&p["value"]) > 0.0).unwrap()["value"]) as i64)
    );
    let emp_drill = post(
        &app,
        "/api/v1/analytics/drill",
        &emp.token,
        co,
        json!({ "spec": { "source": "leads", "range": { "preset": "all_time" } } }),
    )
    .await;
    assert_eq!(emp_drill.body["total"], 2);
    assert!(emp_drill.body["data"].as_array().unwrap().iter().all(|r| r["person"] != Value::Null));

    // Opportunities: amounts, win rate and stage funnel order match the tables.
    let cust =
        post(&app, "/api/v1/customers", &owner, co, json!({ "kind": "business", "display_name": "Rao Wellness" }))
            .await;
    let cust = cust.body["id"].as_str().unwrap().to_owned();
    let mut opps = Vec::new();
    for (title, amount) in
        [("Retreat", "100000"), ("Supplies", "50000"), ("Clinic fit-out", "25000"), ("Herbs", "10000")]
    {
        let r = post(
            &app,
            "/api/v1/opportunities",
            &owner,
            co,
            json!({ "title": title, "customer_id": cust, "amount": amount }),
        )
        .await;
        assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
        opps.push(r.body["id"].as_str().unwrap().parse::<Uuid>().unwrap());
    }
    sqlx::query("UPDATE opportunities SET status = 'won', closed_at = now() WHERE id = ANY($1)")
        .bind(vec![opps[0], opps[1]])
        .execute(db)
        .await
        .unwrap();
    sqlx::query("UPDATE opportunities SET status = 'lost', closed_at = now() WHERE id = $1")
        .bind(opps[2])
        .execute(db)
        .await
        .unwrap();
    let rate = q(
        &app,
        &owner,
        co,
        json!({ "source": "opportunities", "measure": "win_rate", "date_field": "closed", "range": { "preset": "this_month" } }),
    )
    .await;
    assert_eq!(rate["total"], "66.7");
    assert_eq!(rate["kind"], "percent");
    let won = q(
        &app,
        &owner,
        co,
        json!({ "source": "opportunities", "measure": "amount", "date_field": "closed", "range": { "preset": "this_month" },
                "filters": [{ "dim": "status", "value": "won" }] }),
    )
    .await;
    assert_eq!(won["total"], "150000.00");
    let weighted = q(
        &app,
        &owner,
        co,
        json!({ "source": "opportunities", "measure": "weighted", "range": { "preset": "all_time" },
                "filters": [{ "dim": "status", "value": "open" }] }),
    )
    .await;
    let sql_weighted = scalar(
        &app,
        "SELECT coalesce(sum(round(amount * probability / 100.0, 2)), 0)::numeric(16,2)::text FROM opportunities
          WHERE company_id = $1 AND status = 'open' AND deleted_at IS NULL",
        co,
    )
    .await;
    assert_eq!(weighted["total"], json!(sql_weighted));
    let not_won = q(
        &app,
        &owner,
        co,
        json!({ "source": "opportunities", "range": { "preset": "all_time" }, "filters": [{ "dim": "status", "op": "is_not", "value": "won" }] }),
    )
    .await;
    assert_eq!(not_won["total"], "2");

    // Export: CSV of a widget's buckets and records, audited, formula-safe.
    let csv = post(
        &app,
        "/api/v1/analytics/export",
        &owner,
        co,
        json!({ "what": "records", "spec": { "source": "leads", "measure": "value", "range": { "preset": "all_time" } } }),
    )
    .await;
    assert_eq!(csv.status, StatusCode::OK);
    assert!(csv.headers["content-type"].to_str().unwrap().starts_with("text/csv"));
    let text = csv.body.as_str().unwrap();
    assert_eq!(text.lines().count(), 4, "header plus the three leads valued in the company currency");
    assert!(text.contains("\"Dr. Meera Joshi\"") && text.contains("\"120000.00\""));
    let summary = post(
        &app,
        "/api/v1/analytics/export",
        &owner,
        co,
        json!({ "what": "summary", "spec": { "source": "leads", "range": { "preset": "all_time" }, "group_by": "status" } }),
    )
    .await;
    assert!(summary.body.as_str().unwrap().contains("\"total\",\"\",\"5\""));
    let audit = get(&app, "/api/v1/audit-logs?action=analytics.exported", &owner, co).await;
    assert_eq!(audit.body["data"].as_array().map(Vec::len).unwrap_or_else(|| audit.body.as_array().unwrap().len()), 2);

    // Bad specs and missing permissions are refused.
    let bad = |spec: Value| {
        let (app, owner) = (&app, owner.clone());
        async move { post(app, "/api/v1/analytics/query", &owner, co, spec).await }
    };
    assert_eq!(bad(json!({ "source": "payroll" })).await.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        bad(json!({ "source": "leads", "measure": "a.id; drop" })).await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        bad(json!({ "source": "leads", "filters": [{ "dim": "status", "value": "x' OR 1=1" }] })).await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        bad(json!({ "source": "leads", "range": { "preset": "custom", "from": "2020-01-01", "to": "2026-01-01" }, "group_by": "day" }))
            .await
            .status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "too many daily points"
    );
    let leave = post(&app, "/api/v1/analytics/query", &emp.token, co, json!({ "source": "leave" })).await;
    assert_eq!(leave.status, StatusCode::FORBIDDEN);
    let cat = get(&app, "/api/v1/analytics/catalog", &emp.token, co).await;
    let keys: Vec<&str> = cat.body.as_array().unwrap().iter().map(|s| s["key"].as_str().unwrap()).collect();
    assert!(keys.contains(&"leads") && !keys.contains(&"leave"));

    // Forecasts need the intelligence service; without it the API says so.
    let f = post(
        &app,
        "/api/v1/analytics/forecast",
        &owner,
        co,
        json!({ "spec": { "source": "leads", "range": { "preset": "last_12_months" }, "group_by": "month" } }),
    )
    .await;
    assert_eq!(f.status, StatusCode::SERVICE_UNAVAILABLE, "{:?}", f.body);
    let f = post(
        &app,
        "/api/v1/analytics/forecast",
        &owner,
        co,
        json!({ "spec": { "source": "leads", "group_by": "week" } }),
    )
    .await;
    assert_eq!(f.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn dashboards_share_layout_but_never_data() {
    let Some(app) = common::app().await else { return };
    let (_, owner, _) = app.signup(PW).await;
    let co = new_company(&app, &owner).await;
    let emp = join(&app, &owner, co, "employee").await;
    let mgr = join(&app, &owner, co, "manager").await;
    lead(&app, &owner, co, "Owner lead", None).await;
    lead(&app, &emp.token, co, "Employee lead", None).await;

    // Templates offered depend on what each person can see.
    let list = get(&app, "/api/v1/dashboards", &emp.token, co).await;
    assert_eq!(list.status, StatusCode::OK, "{:?}", list.body);
    assert_eq!(list.body["can_share"], false);
    assert_eq!(list.body["home_id"], Value::Null);

    // The owner builds the business dashboard and shares it.
    let r = post(&app, "/api/v1/dashboards", &owner, co, json!({ "template": "business" })).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let biz = r.body["id"].as_str().unwrap().to_owned();
    assert_eq!(r.body["name"], "Business overview");
    assert_eq!(r.body["is_home"], true, "a first dashboard becomes the start page");
    assert_eq!(r.body["widgets"].as_array().unwrap().len(), 10);
    assert!(
        r.body["widgets"]
            .as_array()
            .unwrap()
            .iter()
            .all(|w| w["spec"]["filters"].is_array() && w["spec"]["measure"].is_string()),
        "template specs are stored in full"
    );
    let version = r.body["version"].as_i64().unwrap();
    let shared = call(
        &app,
        Method::PATCH,
        &format!("/api/v1/dashboards/{biz}"),
        &owner,
        co,
        Some(json!({ "is_shared": true, "version": version })),
    )
    .await;
    assert_eq!(shared.status, StatusCode::OK, "{:?}", shared.body);

    // The employee opens it: same layout, leave widget unavailable, numbers scoped to them.
    let seen = get(&app, &format!("/api/v1/dashboards/{biz}"), &emp.token, co).await;
    assert_eq!(seen.status, StatusCode::OK);
    assert_eq!(seen.body["can_edit"], false);
    let widgets = seen.body["widgets"].as_array().unwrap();
    let leave = widgets.iter().find(|w| w["spec"]["source"] == "leave").unwrap();
    assert_eq!(leave["available"], false);
    let leads_widget = widgets.iter().find(|w| w["title"] == "New leads").unwrap();
    let mine = q(&app, &emp.token, co, leads_widget["spec"].clone()).await;
    let all = q(&app, &owner, co, leads_widget["spec"].clone()).await;
    assert_eq!((mine["total"].as_str(), all["total"].as_str()), (Some("1"), Some("2")));
    let edit = call(
        &app,
        Method::PATCH,
        &format!("/api/v1/dashboards/{biz}"),
        &emp.token,
        co,
        Some(json!({ "name": "Mine now", "version": shared.body["version"] })),
    )
    .await;
    assert_eq!(edit.status, StatusCode::FORBIDDEN);

    // The employee's own dashboard from a template skips sources they cannot see; they cannot share it.
    let r = post(&app, "/api/v1/dashboards", &emp.token, co, json!({ "template": "my_work" })).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let mine_id = r.body["id"].as_str().unwrap().to_owned();
    let ws = r.body["widgets"].as_array().unwrap();
    assert!(ws.iter().all(|w| w["spec"]["source"] != "leave"));
    assert_eq!(ws.len(), 7);
    let v = r.body["version"].clone();
    let share = call(
        &app,
        Method::PATCH,
        &format!("/api/v1/dashboards/{mine_id}"),
        &emp.token,
        co,
        Some(json!({ "is_shared": true, "version": v })),
    )
    .await;
    assert_eq!(share.status, StatusCode::FORBIDDEN);
    // Private dashboards are invisible to others, even managers.
    assert_eq!(get(&app, &format!("/api/v1/dashboards/{mine_id}"), &mgr.token, co).await.status, StatusCode::NOT_FOUND);

    // Widgets: chart types must fit their grouping; layout lists every widget once.
    let bad = post(
        &app,
        &format!("/api/v1/dashboards/{mine_id}/widgets"),
        &emp.token,
        co,
        json!({ "title": "Oops", "viz": "line", "spec": { "source": "leads", "group_by": "status" } }),
    )
    .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(bad.body["error"]["details"]["viz"].is_string(), "{:?}", bad.body);
    let forbidden = post(
        &app,
        &format!("/api/v1/dashboards/{mine_id}/widgets"),
        &emp.token,
        co,
        json!({ "title": "Leave", "viz": "kpi", "spec": { "source": "leave" } }),
    )
    .await;
    assert_eq!(forbidden.status, StatusCode::FORBIDDEN);
    let added = post(&app, &format!("/api/v1/dashboards/{mine_id}/widgets"), &emp.token, co,
        json!({ "title": "Leads by status", "viz": "donut", "spec": { "source": "leads", "group_by": "status" }, "width": 4, "height": 2 })).await;
    assert_eq!(added.status, StatusCode::CREATED, "{:?}", added.body);
    let ws = added.body["widgets"].as_array().unwrap();
    assert_eq!(ws.len(), 8);
    let mut order: Vec<Value> = ws.iter().rev().map(|w| json!({ "id": w["id"], "width": 6, "height": 1 })).collect();
    let lay = call(
        &app,
        Method::PUT,
        &format!("/api/v1/dashboards/{mine_id}/layout"),
        &emp.token,
        co,
        Some(json!({ "widgets": order.clone(), "version": added.body["version"] })),
    )
    .await;
    assert_eq!(lay.status, StatusCode::OK, "{:?}", lay.body);
    assert_eq!(lay.body["widgets"][0]["title"], "Leads by status");
    assert!(lay.body["widgets"].as_array().unwrap().iter().all(|w| w["width"] == 6));
    let stale = call(
        &app,
        Method::PUT,
        &format!("/api/v1/dashboards/{mine_id}/layout"),
        &emp.token,
        co,
        Some(json!({ "widgets": order.clone(), "version": added.body["version"] })),
    )
    .await;
    assert_eq!(stale.status, StatusCode::CONFLICT);
    order.pop();
    let missing = call(
        &app,
        Method::PUT,
        &format!("/api/v1/dashboards/{mine_id}/layout"),
        &emp.token,
        co,
        Some(json!({ "widgets": order, "version": lay.body["version"] })),
    )
    .await;
    assert_eq!(missing.status, StatusCode::UNPROCESSABLE_ENTITY);
    let w0 = &lay.body["widgets"][0];
    let upd = call(
        &app,
        Method::PATCH,
        &format!("/api/v1/dashboards/{mine_id}/widgets/{}", w0["id"].as_str().unwrap()),
        &emp.token,
        co,
        Some(json!({ "viz": "bar", "title": "Leads by status (bar)", "version": w0["version"] })),
    )
    .await;
    assert_eq!(upd.status, StatusCode::OK, "{:?}", upd.body);
    assert_eq!(upd.body["widgets"][0]["viz"], "bar");
    let del = call(
        &app,
        Method::DELETE,
        &format!("/api/v1/dashboards/{mine_id}/widgets/{}", w0["id"].as_str().unwrap()),
        &emp.token,
        co,
        None,
    )
    .await;
    assert_eq!(del.body["widgets"].as_array().unwrap().len(), 7);

    // Start page: the employee's own first dashboard; they can switch to the shared one.
    let home = get(&app, "/api/v1/dashboards/home", &emp.token, co).await;
    assert_eq!(home.body["id"], mine_id.as_str());
    let set = call(&app, Method::PUT, &format!("/api/v1/dashboards/{biz}/home"), &emp.token, co, None).await;
    assert_eq!(set.status, StatusCode::NO_CONTENT);
    assert_eq!(get(&app, "/api/v1/dashboards/home", &emp.token, co).await.body["id"], biz.as_str());
    // Manager (no dashboard yet) gets the shared one as a fallback.
    assert_eq!(get(&app, "/api/v1/dashboards/home", &mgr.token, co).await.body, Value::Null);
    assert_eq!(get(&app, "/api/v1/dashboards/home?fallback=true", &mgr.token, co).await.body["id"], biz.as_str());

    // Unsharing removes it from other people's start pages; copies are private.
    let copy = post(&app, "/api/v1/dashboards", &mgr.token, co, json!({ "copy_from": biz })).await;
    assert_eq!(copy.status, StatusCode::CREATED);
    assert_eq!(copy.body["name"], "Business overview (copy)");
    assert_eq!(copy.body["is_shared"], false);
    let cur = get(&app, &format!("/api/v1/dashboards/{biz}"), &owner, co).await;
    let un = call(
        &app,
        Method::PATCH,
        &format!("/api/v1/dashboards/{biz}"),
        &mgr.token,
        co,
        Some(json!({ "is_shared": false, "version": cur.body["version"] })),
    )
    .await;
    assert_eq!(un.status, StatusCode::OK, "managers may edit shared dashboards: {:?}", un.body);
    assert_eq!(get(&app, &format!("/api/v1/dashboards/{biz}"), &emp.token, co).await.status, StatusCode::NOT_FOUND);
    assert_eq!(get(&app, "/api/v1/dashboards/home", &emp.token, co).await.body, Value::Null);

    // Another company cannot reach any of it.
    let (_, stranger, _) = app.signup(PW).await;
    let other = new_company(&app, &stranger).await;
    assert_eq!(get(&app, &format!("/api/v1/dashboards/{biz}"), &stranger, other).await.status, StatusCode::NOT_FOUND);
    let theirs = q(&app, &stranger, other, json!({ "source": "leads", "range": { "preset": "all_time" } })).await;
    assert_eq!(theirs["total"], "0");

    // Deleting: only editors; the owner's start page goes with it.
    assert_eq!(
        call(&app, Method::DELETE, &format!("/api/v1/dashboards/{biz}"), &emp.token, co, None).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        call(&app, Method::DELETE, &format!("/api/v1/dashboards/{biz}"), &owner, co, None).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(get(&app, "/api/v1/dashboards/home", &owner, co).await.body, Value::Null);
}
