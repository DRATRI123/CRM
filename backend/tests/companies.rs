//! Phase 3: companies, organisation structure, members, invitations — end
//! to end through the router against PostgreSQL with RLS.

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

async fn new_company(app: &TestApp, token: &str, name: &str) -> Uuid {
    let r = app.post("/api/v1/companies", json!({ "name": name }), Some(token)).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    r.body["id"].as_str().unwrap().parse().unwrap()
}

async fn role_id(app: &TestApp, token: &str, company: Uuid, template: &str) -> String {
    let r = get(app, "/api/v1/roles", token, company).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    r.body.as_array().unwrap().iter().find(|r| r["template_key"] == template).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn invite_token(app: &TestApp, email: &str) -> String {
    let outbox = app.outbox.lock().unwrap();
    let mail = outbox.iter().rev().find(|m| m.to == email).expect("invitation email");
    mail.body.split("token=").nth(1).unwrap().split_whitespace().next().unwrap().to_owned()
}

/// Invite a fresh user with `template` role and have them accept. Returns (token, membership id).
async fn join(app: &TestApp, owner: &str, company: Uuid, template: Option<&str>, extra: Value) -> (String, String) {
    let (email, token, _) = app.signup(PW).await;
    let mut body = json!({ "email": email });
    if let Some(t) = template {
        body["role_id"] = json!(role_id(app, owner, company, t).await);
    }
    for (k, v) in extra.as_object().unwrap() {
        body[k] = v.clone();
    }
    let r = call(app, Method::POST, "/api/v1/invitations", owner, company, Some(body)).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let link = invite_token(app, &email);
    let r = app.post("/api/v1/invitations/accept", json!({ "token": link }), Some(&token)).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let access = get(app, "/api/v1/company/access", &token, company).await;
    (token, access.body["membership_id"].as_str().unwrap().to_owned())
}

#[tokio::test]
async fn provisioning_creates_owner_headquarters_and_system_roles() {
    let Some(app) = common::app().await else { return };
    let (_, owner, _) = app.signup(PW).await;
    // Unique per run: the test database outlives a single run.
    let tag = &Uuid::now_v7().simple().to_string()[24..];
    let name = format!("Shree Ayurveda {tag} Pvt. Ltd.");
    let expected = format!("shree-ayurveda-{tag}-pvt-ltd");
    let co = new_company(&app, &owner, &name).await;

    let me = app.get("/api/v1/me", &owner).await;
    assert_eq!(me.body["companies"][0]["company_id"], co.to_string());
    assert_eq!(me.body["companies"][0]["is_owner"], true);

    let access = get(&app, "/api/v1/company/access", &owner, co).await;
    assert_eq!(access.body["is_owner"], true);
    assert!(access.body["permissions"].as_array().unwrap().iter().any(|p| p["key"] == "company.branches.delete"));

    let branches = get(&app, "/api/v1/branches", &owner, co).await;
    assert_eq!(branches.body.as_array().unwrap().len(), 1);
    assert_eq!(branches.body[0]["is_headquarters"], true);
    assert_eq!(branches.body[0]["code"], "HQ");
    assert_eq!(branches.body[0]["member_count"], 1);

    let roles = get(&app, "/api/v1/roles", &owner, co).await;
    let keys: Vec<_> = roles.body.as_array().unwrap().iter().map(|r| r["template_key"].as_str().unwrap()).collect();
    assert_eq!(keys, ["admin", "manager", "employee"]);
    assert!(roles.body.as_array().unwrap().iter().all(|r| r["assignable"] == true));

    let profile = get(&app, "/api/v1/company", &owner, co).await;
    assert_eq!(profile.body["slug"], expected);
    assert_eq!(profile.body["currency"], "INR");

    let audit = get(&app, "/api/v1/audit-logs", &owner, co).await;
    assert_eq!(audit.body[0]["action"], "company.created");

    // Same name again: derived slug gets a suffix; an explicit taken slug is a field error.
    let again = app.post("/api/v1/companies", json!({ "name": name }), Some(&owner)).await;
    assert_eq!(again.status, StatusCode::CREATED);
    assert_ne!(again.body["slug"], expected);
    let taken = app.post("/api/v1/companies", json!({ "name": "X", "slug": expected }), Some(&owner)).await;
    assert_eq!(taken.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(taken.body["error"]["details"]["slug"].is_string());

    let overview = app.get("/api/v1/owner/overview", &owner).await;
    assert_eq!(overview.body.as_array().unwrap().len(), 2);
    assert_eq!(overview.body[0]["branches"], 1);
    assert_eq!(overview.body[0]["members"], 1);
}

#[tokio::test]
async fn companies_are_isolated_from_each_other() {
    let Some(app) = common::app().await else { return };
    let (_, a, _) = app.signup(PW).await;
    let (_, b, _) = app.signup(PW).await;
    let co_a = new_company(&app, &a, "Alpha Traders").await;
    let co_b = new_company(&app, &b, "Beta Clinics").await;

    // No header, garbage header, and someone else's company.
    let r = app.get("/api/v1/branches", &a).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert_eq!(get(&app, "/api/v1/branches", &b, co_a).await.status, StatusCode::FORBIDDEN);
    assert_eq!(get(&app, "/api/v1/company", &b, co_a).await.status, StatusCode::FORBIDDEN);
    assert_eq!(get(&app, "/api/v1/branches", &a, Uuid::now_v7()).await.status, StatusCode::FORBIDDEN);

    // A's id for B's branch, inside A's company context, does not exist.
    let b_hq = get(&app, "/api/v1/branches", &b, co_b).await.body[0]["id"].as_str().unwrap().to_owned();
    let r = call(
        &app,
        Method::PATCH,
        &format!("/api/v1/branches/{b_hq}"),
        &a,
        co_a,
        Some(json!({"version": 1, "name": "Mine"})),
    )
    .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = call(&app, Method::DELETE, &format!("/api/v1/branches/{b_hq}"), &a, co_a, None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    // Department in A cannot point at B's branch.
    let r = call(
        &app,
        Method::POST,
        "/api/v1/departments",
        &a,
        co_a,
        Some(json!({"name": "Sales", "code": "SAL", "branch_id": b_hq})),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Overview only lists owned companies.
    let ov = app.get("/api/v1/owner/overview", &a).await;
    assert_eq!(ov.body.as_array().unwrap().len(), 1);
    assert_eq!(ov.body[0]["company_id"], co_a.to_string());
}

#[tokio::test]
async fn invitation_lifecycle_and_employee_permissions() {
    let Some(app) = common::app().await else { return };
    let (_, owner, _) = app.signup(PW).await;
    let co = new_company(&app, &owner, "Gamma Pharma").await;

    let (invitee_email, invitee, _) = app.signup(PW).await;
    let (_, stranger, _) = app.signup(PW).await;
    let role = role_id(&app, &owner, co, "employee").await;
    let r = call(
        &app,
        Method::POST,
        "/api/v1/invitations",
        &owner,
        co,
        Some(json!({"email": invitee_email.to_uppercase(), "role_id": role, "job_title": "Pharmacist"})),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    assert_eq!(r.body["status"], "pending");
    let token = invite_token(&app, &invitee_email);

    // Preview needs no sign-in.
    let p = app.call(Method::GET, &format!("/api/v1/invitations/preview?token={token}"), None, Req::default()).await;
    assert_eq!(p.status, StatusCode::OK);
    assert_eq!(p.body["company_name"], "Gamma Pharma");
    assert_eq!(p.body["email"], invitee_email);
    let p = app.call(Method::GET, "/api/v1/invitations/preview?token=nope", None, Req::default()).await;
    assert_eq!(p.status, StatusCode::NOT_FOUND);

    // Wrong account cannot accept it.
    let r = app.post("/api/v1/invitations/accept", json!({"token": token}), Some(&stranger)).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);

    let r = app.post("/api/v1/invitations/accept", json!({"token": token}), Some(&invitee)).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["company_id"], co.to_string());
    // Single use.
    let r = app.post("/api/v1/invitations/accept", json!({"token": token}), Some(&invitee)).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    // Employee: can see the organisation, cannot change it.
    assert_eq!(get(&app, "/api/v1/branches", &invitee, co).await.status, StatusCode::OK);
    let members = get(&app, "/api/v1/members", &invitee, co).await;
    assert_eq!(members.body.as_array().unwrap().len(), 2);
    let me = members.body.as_array().unwrap().iter().find(|m| m["email"] == invitee_email).unwrap();
    assert_eq!(me["job_title"], "Pharmacist");
    assert_eq!(me["roles"][0]["role_name"], "Employee");
    let r = call(&app, Method::POST, "/api/v1/branches", &invitee, co, Some(json!({"name": "Rajkot", "code": "RJT"})))
        .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(get(&app, "/api/v1/invitations", &invitee, co).await.status, StatusCode::FORBIDDEN);
    assert_eq!(get(&app, "/api/v1/audit-logs", &invitee, co).await.status, StatusCode::FORBIDDEN);
    assert_eq!(get(&app, "/api/v1/roles", &invitee, co).await.status, StatusCode::FORBIDDEN);

    // Already a member: no second invitation.
    let r = call(&app, Method::POST, "/api/v1/invitations", &owner, co, Some(json!({"email": invitee_email}))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Re-inviting replaces the pending invitation; revoke works once.
    let (other_email, _, _) = app.signup(PW).await;
    let first = call(&app, Method::POST, "/api/v1/invitations", &owner, co, Some(json!({"email": other_email}))).await;
    let old_token = invite_token(&app, &other_email);
    let second = call(&app, Method::POST, "/api/v1/invitations", &owner, co, Some(json!({"email": other_email}))).await;
    assert_eq!(second.status, StatusCode::CREATED);
    let list = get(&app, "/api/v1/invitations", &owner, co).await;
    let first_now = list.body.as_array().unwrap().iter().find(|i| i["id"] == first.body["id"]).unwrap();
    assert_eq!(first_now["status"], "revoked");
    let p =
        app.call(Method::GET, &format!("/api/v1/invitations/preview?token={old_token}"), None, Req::default()).await;
    assert_eq!(p.body["status"], "revoked");
    let id = second.body["id"].as_str().unwrap();
    assert_eq!(
        call(&app, Method::DELETE, &format!("/api/v1/invitations/{id}"), &owner, co, None).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        call(&app, Method::DELETE, &format!("/api/v1/invitations/{id}"), &owner, co, None).await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn scopes_are_enforced_in_lists_and_edits() {
    let Some(app) = common::app().await else { return };
    let (_, owner, _) = app.signup(PW).await;
    let co = new_company(&app, &owner, "Delta Retail").await;
    let r =
        call(&app, Method::POST, "/api/v1/branches", &owner, co, Some(json!({"name": "Surat", "code": "srt"}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    assert_eq!(r.body["code"], "SRT");
    let surat = r.body["id"].as_str().unwrap().to_owned();

    // Branch-limited administrator: sees and edits only Surat.
    let (branch_admin, _) = join(&app, &owner, co, None, json!({"branch_id": surat})).await;
    let admin_role = role_id(&app, &owner, co, "admin").await;
    let ba_membership = get(&app, "/api/v1/company/access", &branch_admin, co).await.body["membership_id"].clone();
    let r = call(
        &app,
        Method::PUT,
        &format!("/api/v1/members/{}/roles", ba_membership.as_str().unwrap()),
        &owner,
        co,
        Some(json!({"assignments": [{"role_id": admin_role, "branch_id": surat}]})),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let visible = get(&app, "/api/v1/branches", &branch_admin, co).await;
    let codes: Vec<_> = visible.body.as_array().unwrap().iter().map(|b| b["code"].clone()).collect();
    assert_eq!(codes, [json!("SRT")]);
    let hq = get(&app, "/api/v1/branches", &owner, co).await.body[0]["id"].as_str().unwrap().to_owned();
    let r = call(
        &app,
        Method::PATCH,
        &format!("/api/v1/branches/{hq}"),
        &branch_admin,
        co,
        Some(json!({"version": 1, "name": "Mine"})),
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = call(
        &app,
        Method::PATCH,
        &format!("/api/v1/branches/{surat}"),
        &branch_admin,
        co,
        Some(json!({"version": 1, "phone": "+91 261 000"})),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    // Members list is limited to Surat people too.
    let ms = get(&app, "/api/v1/members", &branch_admin, co).await;
    assert!(ms.body.as_array().unwrap().iter().all(|m| m["branch_id"] == json!(surat)));
    // A new branch is out of reach for a branch-limited grant.
    let r =
        call(&app, Method::POST, "/api/v1/branches", &branch_admin, co, Some(json!({"name": "Vapi", "code": "VAP"})))
            .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);

    // Manager (members.edit at team scope) edits a report, not a peer.
    let (manager, manager_m) = join(&app, &owner, co, Some("manager"), json!({})).await;
    let (_, report_m) = join(&app, &owner, co, Some("employee"), json!({})).await;
    let (_, peer_m) = join(&app, &owner, co, Some("employee"), json!({})).await;
    let r = call(
        &app,
        Method::PATCH,
        &format!("/api/v1/members/{report_m}"),
        &owner,
        co,
        Some(json!({"version": 1, "reports_to_id": manager_m})),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["reports_to_id"], json!(manager_m));
    let r = call(
        &app,
        Method::PATCH,
        &format!("/api/v1/members/{report_m}"),
        &manager,
        co,
        Some(json!({"version": 2, "job_title": "Senior Associate"})),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let r = call(
        &app,
        Method::PATCH,
        &format!("/api/v1/members/{peer_m}"),
        &manager,
        co,
        Some(json!({"version": 1, "job_title": "Nope"})),
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    // Reporting lines cannot loop.
    let r = call(
        &app,
        Method::PATCH,
        &format!("/api/v1/members/{manager_m}"),
        &owner,
        co,
        Some(json!({"version": 1, "reports_to_id": report_m})),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{:?}", r.body);
    // Stale version.
    let r = call(
        &app,
        Method::PATCH,
        &format!("/api/v1/members/{report_m}"),
        &owner,
        co,
        Some(json!({"version": 1, "job_title": "Old"})),
    )
    .await;
    assert_eq!(r.status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn nobody_assigns_more_than_they_hold() {
    let Some(app) = common::app().await else { return };
    let (_, owner, _) = app.signup(PW).await;
    let co = new_company(&app, &owner, "Epsilon HR").await;
    // An "HR" role that may invite and assign, but holds only view rights otherwise.
    let hr_role = Uuid::now_v7();
    sqlx::query("INSERT INTO roles (id, company_id, name) VALUES ($1, $2, 'HR')")
        .bind(hr_role)
        .bind(co)
        .execute(&app.db.owner)
        .await
        .unwrap();
    for key in [
        "company.members.view",
        "company.members.create",
        "company.members.assign",
        "company.profile.view",
        "company.branches.view",
        "company.departments.view",
        // Everything the Employee role holds, so it may be handed out.
        "crm.leads.view",
        "crm.leads.create",
        "crm.leads.edit",
        "crm.customers.view",
        "crm.customers.create",
        "crm.customers.edit",
        "sales.opportunities.view",
        "sales.opportunities.create",
        "sales.opportunities.edit",
        "sales.quotes.view",
        "sales.quotes.create",
        "sales.quotes.edit",
        "sales.orders.view",
        "sales.orders.create",
        "sales.targets.view",
        "work.projects.view",
        "work.tasks.view",
        "work.tasks.create",
        "work.tasks.edit",
        "custom.records.view",
        "custom.records.create",
        "custom.records.edit",
        "analytics.dashboards.view",
        "ai.assistant.view",
        "documents.files.view",
        "documents.files.create",
        "documents.files.edit",
        "documents.files.delete",
        "integrations.messages.create",
    ] {
        sqlx::query(
            "INSERT INTO role_permissions (company_id, role_id, permission_key, scope) VALUES ($1, $2, $3, 'company')",
        )
        .bind(co)
        .bind(hr_role)
        .bind(key)
        .execute(&app.db.owner)
        .await
        .unwrap();
    }
    let (hr, hr_m) = join(&app, &owner, co, None, json!({})).await;
    let r = call(
        &app,
        Method::PUT,
        &format!("/api/v1/members/{hr_m}/roles"),
        &owner,
        co,
        Some(json!({"assignments": [{"role_id": hr_role}]})),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);

    let roles = get(&app, "/api/v1/roles", &owner, co).await;
    assert_eq!(get(&app, "/api/v1/roles", &hr, co).await.status, StatusCode::FORBIDDEN);
    let admin = roles.body.as_array().unwrap().iter().find(|r| r["template_key"] == "admin").unwrap()["id"].clone();
    let employee =
        roles.body.as_array().unwrap().iter().find(|r| r["template_key"] == "employee").unwrap()["id"].clone();

    let (_, target_m) = join(&app, &owner, co, None, json!({})).await;
    let set = |role: Value| json!({"assignments": [{"role_id": role}]});
    let r =
        call(&app, Method::PUT, &format!("/api/v1/members/{target_m}/roles"), &hr, co, Some(set(admin.clone()))).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = call(&app, Method::PUT, &format!("/api/v1/members/{target_m}/roles"), &hr, co, Some(set(employee.clone())))
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    // Cannot invite straight into admin either, nor change own roles.
    let r = call(
        &app,
        Method::POST,
        "/api/v1/invitations",
        &hr,
        co,
        Some(json!({"email": "boss@example.test", "role_id": admin})),
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = call(&app, Method::PUT, &format!("/api/v1/members/{hr_m}/roles"), &hr, co, Some(set(employee))).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn ownership_suspension_and_removal_rules() {
    let Some(app) = common::app().await else { return };
    let (_, owner, _) = app.signup(PW).await;
    let co = new_company(&app, &owner, "Zeta Holdings").await;
    let owner_m =
        get(&app, "/api/v1/company/access", &owner, co).await.body["membership_id"].as_str().unwrap().to_owned();
    let (member, member_m) = join(&app, &owner, co, Some("admin"), json!({})).await;

    // Sole owner cannot drop ownership or suspend/remove themselves.
    let r = call(
        &app,
        Method::PATCH,
        &format!("/api/v1/members/{owner_m}"),
        &owner,
        co,
        Some(json!({"version": 1, "is_owner": false})),
    )
    .await;
    assert_eq!(r.status, StatusCode::CONFLICT);
    let r = call(
        &app,
        Method::PATCH,
        &format!("/api/v1/members/{owner_m}"),
        &owner,
        co,
        Some(json!({"version": 1, "status": "suspended"})),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        call(&app, Method::DELETE, &format!("/api/v1/members/{owner_m}"), &owner, co, None).await.status,
        StatusCode::CONFLICT
    );

    // An administrator cannot touch the owner or grant ownership.
    let r = call(
        &app,
        Method::PATCH,
        &format!("/api/v1/members/{owner_m}"),
        &member,
        co,
        Some(json!({"version": 1, "job_title": "x"})),
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = call(
        &app,
        Method::PATCH,
        &format!("/api/v1/members/{member_m}"),
        &member,
        co,
        Some(json!({"version": 1, "is_owner": true})),
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);

    // Suspension cuts access immediately; reactivation restores it.
    let r = call(
        &app,
        Method::PATCH,
        &format!("/api/v1/members/{member_m}"),
        &owner,
        co,
        Some(json!({"version": 1, "status": "suspended"})),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(get(&app, "/api/v1/branches", &member, co).await.status, StatusCode::FORBIDDEN);
    let r = call(
        &app,
        Method::PATCH,
        &format!("/api/v1/members/{member_m}"),
        &owner,
        co,
        Some(json!({"version": 2, "status": "active"})),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(get(&app, "/api/v1/branches", &member, co).await.status, StatusCode::OK);

    // Transfer ownership, then the old owner can step down.
    let r = call(
        &app,
        Method::PATCH,
        &format!("/api/v1/members/{member_m}"),
        &owner,
        co,
        Some(json!({"version": 3, "is_owner": true})),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let r = call(
        &app,
        Method::PATCH,
        &format!("/api/v1/members/{owner_m}"),
        &owner,
        co,
        Some(json!({"version": 1, "is_owner": false})),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);

    // The new owner removes the old one; access ends, history stays.
    assert_eq!(
        call(&app, Method::DELETE, &format!("/api/v1/members/{owner_m}"), &member, co, None).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(get(&app, "/api/v1/company", &owner, co).await.status, StatusCode::FORBIDDEN);
    let left = get(&app, "/api/v1/members?status=left", &member, co).await;
    assert_eq!(left.body.as_array().unwrap().len(), 1);
    let actions: Vec<_> = get(&app, "/api/v1/audit-logs?action=company.member.", &member, co)
        .await
        .body
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["action"].as_str().unwrap().to_owned())
        .collect();
    assert!(actions.contains(&"company.member.removed".to_owned()));
    assert!(actions.contains(&"company.member.suspended".to_owned()));
}

#[tokio::test]
async fn organisation_structure_rules() {
    let Some(app) = common::app().await else { return };
    let (_, owner, _) = app.signup(PW).await;
    let co = new_company(&app, &owner, "Eta Foods").await;
    let hq = get(&app, "/api/v1/branches", &owner, co).await.body[0].clone();
    let hq_id = hq["id"].as_str().unwrap().to_owned();

    // Headquarters cannot be deleted or made inactive; duplicate codes are field errors.
    assert_eq!(
        call(&app, Method::DELETE, &format!("/api/v1/branches/{hq_id}"), &owner, co, None).await.status,
        StatusCode::CONFLICT
    );
    let r = call(
        &app,
        Method::PATCH,
        &format!("/api/v1/branches/{hq_id}"),
        &owner,
        co,
        Some(json!({"version": 1, "status": "inactive"})),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r =
        call(&app, Method::POST, "/api/v1/branches", &owner, co, Some(json!({"name": "Other", "code": "HQ"}))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(r.body["error"]["details"]["code"].is_string());

    // Moving the headquarters flag.
    let r = call(&app, Method::POST, "/api/v1/branches", &owner, co, Some(json!({"name": "Vadodara", "code": "VDR"})))
        .await;
    let vdr = r.body["id"].as_str().unwrap().to_owned();
    let r = call(
        &app,
        Method::PATCH,
        &format!("/api/v1/branches/{vdr}"),
        &owner,
        co,
        Some(json!({"version": 1, "is_headquarters": true})),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let list = get(&app, "/api/v1/branches", &owner, co).await;
    assert_eq!(list.body[0]["id"], json!(vdr));
    assert_eq!(list.body.as_array().unwrap().iter().filter(|b| b["is_headquarters"] == true).count(), 1);

    // Departments: nesting, cycle prevention, in-use protection.
    let mk = |name: &str, code: &str, parent: Option<&str>| json!({"name": name, "code": code, "parent_id": parent, "branch_id": vdr});
    let ops = call(&app, Method::POST, "/api/v1/departments", &owner, co, Some(mk("Operations", "OPS", None))).await;
    assert_eq!(ops.status, StatusCode::CREATED, "{:?}", ops.body);
    let ops_id = ops.body["id"].as_str().unwrap().to_owned();
    let wh =
        call(&app, Method::POST, "/api/v1/departments", &owner, co, Some(mk("Warehouse", "WH", Some(&ops_id)))).await;
    let wh_id = wh.body["id"].as_str().unwrap().to_owned();
    let r = call(
        &app,
        Method::PATCH,
        &format!("/api/v1/departments/{ops_id}"),
        &owner,
        co,
        Some(json!({"version": 1, "parent_id": wh_id})),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        call(&app, Method::DELETE, &format!("/api/v1/departments/{ops_id}"), &owner, co, None).await.status,
        StatusCode::CONFLICT
    );
    // Branch with departments cannot go.
    assert_eq!(
        call(&app, Method::DELETE, &format!("/api/v1/branches/{hq_id}"), &owner, co, None).await.status,
        StatusCode::CONFLICT
    );
    assert_eq!(
        call(&app, Method::DELETE, &format!("/api/v1/departments/{wh_id}"), &owner, co, None).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        call(&app, Method::DELETE, &format!("/api/v1/departments/{ops_id}"), &owner, co, None).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(get(&app, "/api/v1/departments", &owner, co).await.body, json!([]));

    // Company profile edit with optimistic concurrency.
    let r = call(&app, Method::PATCH, "/api/v1/company", &owner, co,
        Some(json!({"version": 1, "tax_id": "24aaacs1234a1z5", "brand_color": "#0F6E5F", "address": {"city": "Vadodara"}}))).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["tax_id"], "24AAACS1234A1Z5");
    assert_eq!(r.body["version"], 2);
    let r = call(&app, Method::PATCH, "/api/v1/company", &owner, co, Some(json!({"version": 1, "name": "Late"}))).await;
    assert_eq!(r.status, StatusCode::CONFLICT);
    let r =
        call(&app, Method::PATCH, "/api/v1/company", &owner, co, Some(json!({"version": 2, "brand_color": "green"})))
            .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
}

/// Someone who owns two companies must not have one company's membership
/// count towards the other (regression: RLS showed a user's own memberships
/// of every company, even inside one company's context).
#[tokio::test]
async fn owning_two_companies_keeps_them_apart() {
    let Some(app) = common::app().await else { return };
    let (_, owner, _) = app.signup(PW).await;
    let a = new_company(&app, &owner, "Amla Exports").await;
    let b = new_company(&app, &owner, "Bael Botanicals").await;
    let owner_a =
        get(&app, "/api/v1/company/access", &owner, a).await.body["membership_id"].as_str().unwrap().to_owned();

    // Still the sole owner of A, although also an owner of B.
    let r = call(
        &app,
        Method::PATCH,
        &format!("/api/v1/members/{owner_a}"),
        &owner,
        a,
        Some(json!({"version": 1, "is_owner": false})),
    )
    .await;
    assert_eq!(r.status, StatusCode::CONFLICT, "{:?}", r.body);

    // Records are placed in the branch of the company they belong to.
    for co in [a, b] {
        let r = call(&app, Method::POST, "/api/v1/leads", &owner, co, Some(json!({"full_name": "Neem Clinic"}))).await;
        assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
        let branch: Uuid = sqlx::query_scalar("SELECT branch_id FROM leads WHERE id = $1::uuid")
            .bind(r.body["id"].as_str().unwrap())
            .fetch_one(&app.db.owner)
            .await
            .unwrap();
        let owner_of: Uuid = sqlx::query_scalar("SELECT company_id FROM branches WHERE id = $1")
            .bind(branch)
            .fetch_one(&app.db.owner)
            .await
            .unwrap();
        assert_eq!(owner_of, co);
    }

    // Each company's member list holds only its own people.
    for co in [a, b] {
        let r = get(&app, "/api/v1/members", &owner, co).await;
        assert_eq!(r.body["data"].as_array().map(Vec::len).unwrap_or_else(|| r.body.as_array().unwrap().len()), 1);
    }
    // The switcher (no company in context) still lists both.
    let me = app.get("/api/v1/me", &owner).await;
    assert_eq!(me.body["companies"].as_array().unwrap().len(), 2);
}
