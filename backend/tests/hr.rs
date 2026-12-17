//! Phase 4: role editor, employee profiles, salary protection, shifts,
//! holidays, attendance and leave — end to end against PostgreSQL with RLS.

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

/// Invite + accept. Returns (token, membership id).
async fn join(app: &TestApp, owner: &str, company: Uuid, template: Option<&str>) -> (String, String) {
    let (email, token, _) = app.signup(PW).await;
    let mut body = json!({ "email": email });
    if let Some(t) = template {
        body["role_id"] = json!(role_id(app, owner, company, t).await);
    }
    let r = send(app, Method::POST, "/api/v1/invitations", owner, company, body).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let link = {
        let outbox = app.outbox.lock().unwrap();
        let mail = outbox.iter().rev().find(|m| m.to == email).unwrap();
        mail.body.split("token=").nth(1).unwrap().split_whitespace().next().unwrap().to_owned()
    };
    let r = app.post("/api/v1/invitations/accept", json!({ "token": link }), Some(&token)).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let access = get(app, "/api/v1/company/access", &token, company).await;
    (token, access.body["membership_id"].as_str().unwrap().to_owned())
}

async fn set_manager(app: &TestApp, owner: &str, co: Uuid, member: &str, manager: &str) {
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

#[tokio::test]
async fn role_editor_prevents_escalation() {
    let Some(app) = common::app().await else { return };
    let (_, owner, _) = app.signup(PW).await;
    let co = new_company(&app, &owner).await;

    // Owner builds an "HR lead" role that may manage roles, with team-only leave visibility.
    let r = send(
        &app,
        Method::POST,
        "/api/v1/roles",
        &owner,
        co,
        json!({ "name": "HR lead", "description": "People operations", "permissions": [
            { "key": "company.roles.view", "scope": "company" },
            { "key": "company.roles.create", "scope": "company" },
            { "key": "company.roles.edit", "scope": "company" },
            { "key": "company.roles.delete", "scope": "company" },
            { "key": "hr.leave.view", "scope": "team" },
        ]}),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let hr_role = r.body["id"].as_str().unwrap().to_owned();
    assert_eq!(r.body["permissions"].as_array().unwrap().len(), 5);

    // Bad input.
    let dup = send(&app, Method::POST, "/api/v1/roles", &owner, co, json!({ "name": "HR lead" })).await;
    assert_eq!(dup.status, StatusCode::UNPROCESSABLE_ENTITY);
    let bad = send(
        &app,
        Method::POST,
        "/api/v1/roles",
        &owner,
        co,
        json!({ "name": "X", "permissions": [{ "key": "hr.leave.fly", "scope": "own" }] }),
    )
    .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Give it to someone.
    let (lead, lead_m) = join(&app, &owner, co, None).await;
    let r = send(
        &app,
        Method::PUT,
        &format!("/api/v1/members/{lead_m}/roles"),
        &owner,
        co,
        json!({ "assignments": [{ "role_id": hr_role }] }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);

    // The lead cannot grant broader scope, nor permissions they lack.
    let wide = send(
        &app,
        Method::POST,
        "/api/v1/roles",
        &lead,
        co,
        json!({ "name": "Wide", "permissions": [{ "key": "hr.leave.view", "scope": "company" }] }),
    )
    .await;
    assert_eq!(wide.status, StatusCode::FORBIDDEN, "{:?}", wide.body);
    let salary = send(
        &app,
        Method::POST,
        "/api/v1/roles",
        &lead,
        co,
        json!({ "name": "Pay", "permissions": [{ "key": "hr.salary.view", "scope": "own" }] }),
    )
    .await;
    assert_eq!(salary.status, StatusCode::FORBIDDEN);
    let ok = send(
        &app,
        Method::POST,
        "/api/v1/roles",
        &lead,
        co,
        json!({ "name": "Team leave", "permissions": [{ "key": "hr.leave.view", "scope": "own" }] }),
    )
    .await;
    assert_eq!(ok.status, StatusCode::CREATED, "{:?}", ok.body);
    let team_role = ok.body["id"].as_str().unwrap().to_owned();

    // The lead cannot touch roles holding more than they have.
    let admin = role_id(&app, &owner, co, "admin").await;
    let manager = role_id(&app, &owner, co, "manager").await;
    let d = get(&app, &format!("/api/v1/roles/{manager}"), &lead, co).await;
    assert_eq!(d.body["editable"], false);
    let r = send(
        &app,
        Method::PATCH,
        &format!("/api/v1/roles/{manager}"),
        &lead,
        co,
        json!({ "version": d.body["version"], "permissions": [] }),
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);

    // Administrator is locked even for owners; system roles keep their names.
    let a = get(&app, &format!("/api/v1/roles/{admin}"), &owner, co).await;
    assert_eq!(a.body["locked"], true);
    let r = send(
        &app,
        Method::PATCH,
        &format!("/api/v1/roles/{admin}"),
        &owner,
        co,
        json!({ "version": a.body["version"], "permissions": [] }),
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let m = get(&app, &format!("/api/v1/roles/{manager}"), &owner, co).await;
    let r = send(
        &app,
        Method::PATCH,
        &format!("/api/v1/roles/{manager}"),
        &owner,
        co,
        json!({ "version": m.body["version"], "name": "Boss" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Editing with a stale version, then properly.
    let t = get(&app, &format!("/api/v1/roles/{team_role}"), &lead, co).await;
    let v = t.body["version"].as_i64().unwrap();
    let r = send(
        &app,
        Method::PATCH,
        &format!("/api/v1/roles/{team_role}"),
        &lead,
        co,
        json!({ "version": v + 1, "name": "Y" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::CONFLICT);
    let r = send(
        &app,
        Method::PATCH,
        &format!("/api/v1/roles/{team_role}"),
        &lead,
        co,
        json!({ "version": v, "name": "Team leave view", "permissions": [{ "key": "hr.leave.view", "scope": "team" }] }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["permissions"][0]["scope"], "team");

    // Delete: system → 409, held → 409, unheld → 204.
    assert_eq!(
        call(&app, Method::DELETE, &format!("/api/v1/roles/{manager}"), &owner, co, None).await.status,
        StatusCode::CONFLICT
    );
    assert_eq!(
        call(&app, Method::DELETE, &format!("/api/v1/roles/{hr_role}"), &owner, co, None).await.status,
        StatusCode::CONFLICT
    );
    assert_eq!(
        call(&app, Method::DELETE, &format!("/api/v1/roles/{team_role}"), &lead, co, None).await.status,
        StatusCode::NO_CONTENT
    );

    let audit = get(&app, "/api/v1/audit-logs?action=company.role.", &owner, co).await;
    let actions: Vec<_> = audit.body.as_array().unwrap().iter().map(|a| a["action"].as_str().unwrap()).collect();
    assert!(actions.contains(&"company.role.created") && actions.contains(&"company.role.deleted"));
}

#[tokio::test]
async fn salary_is_encrypted_and_visible_only_to_permitted_people() {
    let Some(app) = common::app().await else { return };
    let (_, owner, _) = app.signup(PW).await;
    let co = new_company(&app, &owner).await;
    let (mgr, mgr_m) = join(&app, &owner, co, Some("manager")).await;
    let (emp, emp_m) = join(&app, &owner, co, Some("employee")).await;
    let (peer, _) = join(&app, &owner, co, Some("employee")).await;
    set_manager(&app, &owner, co, &emp_m, &mgr_m).await;

    let r = send(
        &app,
        Method::POST,
        &format!("/api/v1/employees/{emp_m}/compensation"),
        &owner,
        co,
        json!({ "effective_from": "2026-04-01", "amount": "48,500", "frequency": "monthly", "note": "Annual revision" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    assert_eq!(r.body["amount"], "48500.00");
    assert_eq!(r.body["currency"], "INR");

    // The employee sees their own salary; their manager sees the profile but not the salary.
    let own = get(&app, &format!("/api/v1/employees/{emp_m}/compensation"), &emp, co).await;
    assert_eq!(own.status, StatusCode::OK);
    assert_eq!(own.body[0]["amount"], "48500.00");
    let p = get(&app, &format!("/api/v1/employees/{emp_m}"), &mgr, co).await;
    assert_eq!(p.status, StatusCode::OK);
    assert_eq!(p.body["can_view_salary"], false);
    assert_eq!(
        get(&app, &format!("/api/v1/employees/{emp_m}/compensation"), &mgr, co).await.status,
        StatusCode::FORBIDDEN
    );
    // A colleague outside the team sees neither.
    assert_eq!(get(&app, &format!("/api/v1/employees/{emp_m}"), &peer, co).await.status, StatusCode::FORBIDDEN);
    assert_eq!(
        get(&app, &format!("/api/v1/employees/{emp_m}/compensation"), &peer, co).await.status,
        StatusCode::FORBIDDEN
    );
    // Nobody records their own salary without the permission.
    let r = send(
        &app,
        Method::POST,
        &format!("/api/v1/employees/{emp_m}/compensation"),
        &emp,
        co,
        json!({ "effective_from": "2026-05-01", "amount": "999999", "frequency": "monthly" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);

    // Stored encrypted; the audit log never carries the amount.
    let blob: Vec<u8> = sqlx::query_scalar("SELECT ciphertext FROM employee_compensation WHERE company_id = $1")
        .bind(co)
        .fetch_one(&app.db.owner)
        .await
        .unwrap();
    assert!(!String::from_utf8_lossy(&blob).contains("48500"));
    let audit = get(&app, "/api/v1/audit-logs?action=hr.compensation.recorded", &owner, co).await;
    assert_eq!(audit.body.as_array().unwrap().len(), 1);
    assert!(!audit.body.to_string().contains("48500"));

    // Self-service profile edits; employment details are HR-only.
    let p = get(&app, &format!("/api/v1/employees/{emp_m}"), &emp, co).await;
    assert_eq!(p.body["version"], 0);
    assert_eq!(p.body["shift_name"], "General");
    let r = send(
        &app,
        Method::PATCH,
        &format!("/api/v1/employees/{emp_m}"),
        &emp,
        co,
        json!({ "version": 0, "phone": "+91 98250 00000",
                "emergency_contacts": [{ "name": "Meera", "relationship": "Sister", "phone": "+91 99000 11111" }] }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["version"], 1);
    let r = send(
        &app,
        Method::PATCH,
        &format!("/api/v1/employees/{emp_m}"),
        &emp,
        co,
        json!({ "version": 1, "employment_type": "contract" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = send(
        &app,
        Method::PATCH,
        &format!("/api/v1/employees/{emp_m}"),
        &mgr,
        co,
        json!({ "version": 1, "phone": "1" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "managers view, they do not edit");
    let r = send(
        &app,
        Method::PATCH,
        &format!("/api/v1/employees/{emp_m}"),
        &owner,
        co,
        json!({ "version": 0, "phone": "1" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::CONFLICT);
    let r = send(
        &app,
        Method::PATCH,
        &format!("/api/v1/employees/{emp_m}"),
        &owner,
        co,
        json!({ "version": 1, "employment_type": "contract" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["employment_type"], "contract");
    assert_eq!(r.body["phone"], "+91 98250 00000");
}

#[tokio::test]
async fn attendance_check_in_out_and_team_visibility() {
    let Some(app) = common::app().await else { return };
    let (_, owner, _) = app.signup(PW).await;
    let co = new_company(&app, &owner).await;
    let (mgr, mgr_m) = join(&app, &owner, co, Some("manager")).await;
    let (emp, emp_m) = join(&app, &owner, co, Some("employee")).await;
    let (peer, peer_m) = join(&app, &owner, co, Some("employee")).await;
    set_manager(&app, &owner, co, &emp_m, &mgr_m).await;

    let t = get(&app, "/api/v1/attendance/today", &emp, co).await;
    assert_eq!(t.status, StatusCode::OK);
    assert!(t.body["record"].is_null());
    assert_eq!(t.body["shift"]["start_time"], "09:30");
    let date = t.body["work_date"].as_str().unwrap().to_owned();

    assert_eq!(
        send(&app, Method::POST, "/api/v1/attendance/check-out", &emp, co, json!({})).await.status,
        StatusCode::CONFLICT
    );
    let r = send(&app, Method::POST, "/api/v1/attendance/check-in", &emp, co, json!({})).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert!(r.body["record"]["check_in"].is_string());
    assert_eq!(
        send(&app, Method::POST, "/api/v1/attendance/check-in", &emp, co, json!({})).await.status,
        StatusCode::CONFLICT
    );
    let r = send(&app, Method::POST, "/api/v1/attendance/check-out", &emp, co, json!({})).await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(r.body["record"]["worked_minutes"].is_number());
    assert_eq!(
        send(&app, Method::POST, "/api/v1/attendance/check-out", &emp, co, json!({})).await.status,
        StatusCode::CONFLICT
    );
    send(&app, Method::POST, "/api/v1/attendance/check-in", &peer, co, json!({})).await;

    let range = format!("/api/v1/attendance?from={date}&to={date}");
    // Manager (team scope) sees the report but not the peer; employees see only themselves.
    let m = get(&app, &range, &mgr, co).await;
    let names: Vec<_> = m.body.as_array().unwrap().iter().map(|r| r["membership_id"].as_str().unwrap()).collect();
    assert_eq!(names, [emp_m.as_str()]);
    let p = get(&app, &range, &peer, co).await;
    assert_eq!(p.body.as_array().unwrap().len(), 1);
    assert_eq!(p.body[0]["membership_id"], peer_m);
    assert_eq!(get(&app, &format!("{range}&membership_id={emp_m}"), &peer, co).await.status, StatusCode::FORBIDDEN);
    let all = get(&app, &range, &owner, co).await;
    assert_eq!(all.body.as_array().unwrap().len(), 2);
    assert_eq!(
        get(&app, "/api/v1/attendance?from=2026-01-01&to=2026-06-01", &owner, co).await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );

    // Corrections: need a reason, a matching version, and are not for yourself.
    let rec = &all.body.as_array().unwrap().iter().find(|r| r["membership_id"] == emp_m).unwrap().clone();
    let body = json!({ "membership_id": emp_m, "work_date": date, "check_in": rec["check_in"], "check_out": null,
                       "note": "", "version": rec["version"] });
    assert_eq!(
        send(&app, Method::PUT, "/api/v1/attendance", &owner, co, body.clone()).await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let mut fixed = body.clone();
    fixed["note"] = json!("Forgot to check out; left at 18:30");
    let r = send(&app, Method::PUT, "/api/v1/attendance", &mgr, co, fixed.clone()).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "managers lack hr.attendance.edit");
    let r = send(&app, Method::PUT, "/api/v1/attendance", &owner, co, fixed.clone()).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["source"], "manual");
    assert!(r.body["check_out"].is_null());
    assert_eq!(send(&app, Method::PUT, "/api/v1/attendance", &owner, co, fixed).await.status, StatusCode::CONFLICT);

    let s = get(
        &app,
        &format!("/api/v1/attendance/summary?year={}&month={}", &date[..4], date[5..7].trim_start_matches('0')),
        &emp,
        co,
    )
    .await;
    assert_eq!(s.status, StatusCode::OK, "{:?}", s.body);
    assert_eq!(s.body["present_days"], 1);
}

#[tokio::test]
async fn leave_requests_balances_and_approvals() {
    let Some(app) = common::app().await else { return };
    let (_, owner, _) = app.signup(PW).await;
    let co = new_company(&app, &owner).await;
    let (mgr, mgr_m) = join(&app, &owner, co, Some("manager")).await;
    let (emp, emp_m) = join(&app, &owner, co, Some("employee")).await;
    let (peer, _) = join(&app, &owner, co, Some("employee")).await;
    set_manager(&app, &owner, co, &emp_m, &mgr_m).await;

    let types = get(&app, "/api/v1/leave-types", &emp, co).await;
    let cl = types.body.as_array().unwrap().iter().find(|t| t["code"] == "CL").unwrap().clone();
    assert_eq!(cl["annual_allowance"], 12.0);
    let cl_id = cl["id"].as_str().unwrap().to_owned();

    // A holiday on Wednesday; Sunday is the default day off.
    let h =
        send(&app, Method::POST, "/api/v1/holidays", &owner, co, json!({ "on_date": "2027-03-03", "name": "Holi" }))
            .await;
    assert_eq!(h.status, StatusCode::CREATED, "{:?}", h.body);
    assert_eq!(
        send(&app, Method::POST, "/api/v1/holidays", &emp, co, json!({ "on_date": "2027-03-04", "name": "X" }))
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    let dup =
        send(&app, Method::POST, "/api/v1/holidays", &owner, co, json!({ "on_date": "2027-03-03", "name": "Again" }))
            .await;
    assert_eq!(dup.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Mon 1 – Sun 7 March 2027: 7 days − Sunday − Holi = 5.
    let r = send(
        &app,
        Method::POST,
        "/api/v1/leave-requests",
        &emp,
        co,
        json!({ "leave_type_id": cl_id, "start_date": "2027-03-01", "end_date": "2027-03-07", "reason": "Family wedding" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    assert_eq!(r.body["days"], 5.0);
    assert_eq!(r.body["can_decide"], false);
    let req_id = r.body["id"].as_str().unwrap().to_owned();
    let version = r.body["version"].clone();

    // Overlap, allowance, and a request made only of days off.
    let overlap = send(
        &app,
        Method::POST,
        "/api/v1/leave-requests",
        &emp,
        co,
        json!({ "leave_type_id": cl_id, "start_date": "2027-03-05", "end_date": "2027-03-05" }),
    )
    .await;
    assert_eq!(overlap.status, StatusCode::CONFLICT);
    let too_many = send(
        &app,
        Method::POST,
        "/api/v1/leave-requests",
        &emp,
        co,
        json!({ "leave_type_id": cl_id, "start_date": "2027-03-08", "end_date": "2027-03-20" }),
    )
    .await;
    assert_eq!(too_many.status, StatusCode::UNPROCESSABLE_ENTITY, "{:?}", too_many.body);
    let sunday = send(
        &app,
        Method::POST,
        "/api/v1/leave-requests",
        &emp,
        co,
        json!({ "leave_type_id": cl_id, "start_date": "2027-03-14", "end_date": "2027-03-14" }),
    )
    .await;
    assert_eq!(sunday.status, StatusCode::UNPROCESSABLE_ENTITY);

    let b = get(&app, "/api/v1/leave/balances?year=2027", &emp, co).await;
    let clb = b.body.as_array().unwrap().iter().find(|b| b["code"] == "CL").unwrap().clone();
    assert_eq!((clb["pending"].as_f64(), clb["available"].as_f64()), (Some(5.0), Some(7.0)));

    // Who can see and decide.
    let team = get(&app, "/api/v1/leave-requests?view=team&status=pending", &mgr, co).await;
    assert_eq!(team.body.as_array().unwrap().len(), 1);
    assert_eq!(team.body[0]["can_decide"], true);
    assert_eq!(get(&app, "/api/v1/leave-requests?view=team", &peer, co).await.status, StatusCode::FORBIDDEN);
    assert_eq!(
        get(&app, &format!("/api/v1/leave/balances?membership_id={emp_m}"), &peer, co).await.status,
        StatusCode::FORBIDDEN
    );
    let decision = format!("/api/v1/leave-requests/{req_id}/decision");
    assert_eq!(
        send(&app, Method::POST, &decision, &emp, co, json!({ "version": version, "approve": true })).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        send(&app, Method::POST, &decision, &peer, co, json!({ "version": version, "approve": true })).await.status,
        StatusCode::NOT_FOUND
    );

    let r =
        send(&app, Method::POST, &decision, &mgr, co, json!({ "version": version, "approve": true, "note": "Enjoy" }))
            .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["status"], "approved");
    assert_eq!(r.body["can_cancel"], true, "approvers may cancel leave that has not started");
    let v2 = r.body["version"].clone();
    assert_eq!(
        send(&app, Method::POST, &decision, &mgr, co, json!({ "version": v2, "approve": false })).await.status,
        StatusCode::CONFLICT
    );
    let b = get(&app, &format!("/api/v1/leave/balances?year=2027&membership_id={emp_m}"), &mgr, co).await;
    let clb = b.body.as_array().unwrap().iter().find(|b| b["code"] == "CL").unwrap().clone();
    assert_eq!((clb["used"].as_f64(), clb["pending"].as_f64()), (Some(5.0), Some(0.0)));

    // The employee cancels; days return to the balance.
    let r = send(
        &app,
        Method::POST,
        &format!("/api/v1/leave-requests/{req_id}/cancel"),
        &emp,
        co,
        json!({ "version": v2 }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["status"], "cancelled");

    // A Saturday-and-Sunday-off shift changes the count.
    let s = send(
        &app,
        Method::POST,
        "/api/v1/shifts",
        &owner,
        co,
        json!({ "name": "Clinic", "start_time": "10:00", "end_time": "19:00", "weekly_off": [0, 6] }),
    )
    .await;
    assert_eq!(s.status, StatusCode::CREATED, "{:?}", s.body);
    let shift = s.body["id"].as_str().unwrap().to_owned();
    assert_eq!(
        send(
            &app,
            Method::POST,
            "/api/v1/shifts",
            &mgr,
            co,
            json!({ "name": "N", "start_time": "1:00", "end_time": "2:00" })
        )
        .await
        .status,
        StatusCode::FORBIDDEN
    );
    let p = get(&app, &format!("/api/v1/employees/{emp_m}"), &owner, co).await;
    let r = send(
        &app,
        Method::PATCH,
        &format!("/api/v1/employees/{emp_m}"),
        &owner,
        co,
        json!({ "version": p.body["version"], "shift_id": shift }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["shift_name"], "Clinic");
    let r = send(
        &app,
        Method::POST,
        "/api/v1/leave-requests",
        &emp,
        co,
        json!({ "leave_type_id": cl_id, "start_date": "2027-04-05", "end_date": "2027-04-11" }),
    )
    .await;
    assert_eq!(r.body["days"], 5.0);
    let half = send(
        &app,
        Method::POST,
        "/api/v1/leave-requests",
        &emp,
        co,
        json!({ "leave_type_id": cl_id, "start_date": "2027-04-12", "end_date": "2027-04-12", "half_day": true }),
    )
    .await;
    assert_eq!(half.body["days"], 0.5);

    // Shift deletion rules.
    let shifts = get(&app, "/api/v1/shifts", &emp, co).await;
    let general = shifts.body.as_array().unwrap().iter().find(|s| s["is_default"] == true).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        call(&app, Method::DELETE, &format!("/api/v1/shifts/{general}"), &owner, co, None).await.status,
        StatusCode::CONFLICT
    );
    assert_eq!(
        call(&app, Method::DELETE, &format!("/api/v1/shifts/{shift}"), &owner, co, None).await.status,
        StatusCode::CONFLICT
    );

    // Leave types: configure permission required; deactivated types cannot be requested.
    assert_eq!(
        send(&app, Method::POST, "/api/v1/leave-types", &mgr, co, json!({ "name": "Study", "code": "ST" }))
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    let st = send(
        &app,
        Method::POST,
        "/api/v1/leave-types",
        &owner,
        co,
        json!({ "name": "Study", "code": "st", "annual_allowance": 3 }),
    )
    .await;
    assert_eq!(st.status, StatusCode::CREATED, "{:?}", st.body);
    assert_eq!(st.body["code"], "ST");
    let r = send(
        &app,
        Method::PATCH,
        &format!("/api/v1/leave-types/{}", st.body["id"].as_str().unwrap()),
        &owner,
        co,
        json!({ "version": st.body["version"], "is_active": false }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK);
    let r = send(
        &app,
        Method::POST,
        "/api/v1/leave-requests",
        &emp,
        co,
        json!({ "leave_type_id": st.body["id"], "start_date": "2027-05-03", "end_date": "2027-05-03" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
}
