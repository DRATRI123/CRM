//! Phase 6b: projects, tasks with dependencies and recurrence, timers and
//! timesheets — end to end against PostgreSQL with RLS.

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

fn uid(r: &Res) -> String {
    r.body["id"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn projects_tasks_dependencies_recurrence_and_time() {
    let Some(app) = common::app().await else { return };
    let (_, owner, _) = app.signup(PW).await;
    let co = new_company(&app, &owner).await;
    let member = join(&app, &owner, co, "employee").await;
    let outsider = join(&app, &owner, co, "employee").await;
    let _ = (&member.membership, &outsider.membership);

    // A project with one employee as member.
    let r = post(
        &app,
        "/api/v1/projects",
        &owner,
        co,
        json!({
            "code": "web", "name": "Clinic website", "member_ids": [member.user]
        }),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    assert_eq!(r.body["code"], "WEB");
    let project = uid(&r);
    assert_eq!(r.body["members"].as_array().unwrap().len(), 2);

    // Codes are unique and validated.
    let r = post(&app, "/api/v1/projects", &owner, co, json!({ "code": "WEB", "name": "Again" })).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{:?}", r.body);
    let r = post(&app, "/api/v1/projects", &owner, co, json!({ "code": "1X", "name": "Bad" })).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Employees: membership grants visibility, otherwise nothing.
    let r = get(&app, "/api/v1/projects", &member.token, co).await;
    assert_eq!(r.body["total"], 1, "{:?}", r.body);
    let r = get(&app, "/api/v1/projects", &outsider.token, co).await;
    assert_eq!(r.body["total"], 0, "{:?}", r.body);
    let r = get(&app, &format!("/api/v1/projects/{project}"), &outsider.token, co).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = post(&app, "/api/v1/projects", &member.token, co, json!({ "code": "NOPE", "name": "x" })).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);

    // Tasks are numbered per project.
    let mk = |title: &str| json!({ "title": title, "project_id": project, "priority": "high" });
    let r = post(&app, "/api/v1/tasks", &owner, co, mk("Design home page")).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    assert_eq!(r.body["key"], "WEB-1");
    let t1 = uid(&r);
    let r = post(&app, "/api/v1/tasks", &owner, co, mk("Build home page")).await;
    assert_eq!(r.body["key"], "WEB-2");
    let t2 = uid(&r);

    let r = get(&app, &format!("/api/v1/tasks/{t1}"), &member.token, co).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["can_edit"], true, "members may work on project tasks");
    let r = get(&app, &format!("/api/v1/tasks/{t1}"), &outsider.token, co).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = get(&app, "/api/v1/tasks", &outsider.token, co).await;
    assert_eq!(r.body["total"], 0);

    // A member's own task in the project; the outsider's personal task stays private.
    let r = post(&app, "/api/v1/tasks", &member.token, co, mk("Write copy")).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    assert_eq!(r.body["assignee_user_id"], member.user.as_str());
    let r = post(&app, "/api/v1/tasks", &outsider.token, co, json!({ "title": "Personal errand" })).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    assert!(r.body["key"].is_null());
    let personal = uid(&r);
    let r = get(&app, &format!("/api/v1/tasks/{personal}"), &member.token, co).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    // Dependencies: t2 waits for t1; the reverse would be a cycle.
    let r = post(&app, &format!("/api/v1/tasks/{t2}/dependencies"), &owner, co, json!({ "depends_on_id": t1 })).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let r = post(&app, &format!("/api/v1/tasks/{t1}/dependencies"), &owner, co, json!({ "depends_on_id": t2 })).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{:?}", r.body);
    let r =
        post(&app, &format!("/api/v1/tasks/{t2}/dependencies"), &owner, co, json!({ "depends_on_id": personal })).await;
    assert_ne!(r.status, StatusCode::OK, "other people's or other projects' tasks cannot be linked");

    let r = get(&app, &format!("/api/v1/tasks/{t2}"), &owner, co).await;
    assert_eq!(r.body["blocked"], true);
    let v2 = r.body["version"].as_i64().unwrap();
    let r =
        post(&app, &format!("/api/v1/tasks/{t2}/move"), &owner, co, json!({ "version": v2, "status": "done" })).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "blocked tasks cannot finish: {:?}", r.body);

    // Board moves are versioned.
    let r = get(&app, &format!("/api/v1/tasks/{t1}"), &owner, co).await;
    let v1 = r.body["version"].as_i64().unwrap();
    let r =
        post(&app, &format!("/api/v1/tasks/{t1}/move"), &owner, co, json!({ "version": v1, "status": "in_progress" }))
            .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let r =
        post(&app, &format!("/api/v1/tasks/{t1}/move"), &owner, co, json!({ "version": v1, "status": "done" })).await;
    assert_eq!(r.status, StatusCode::CONFLICT);
    let v1 = get(&app, &format!("/api/v1/tasks/{t1}"), &owner, co).await.body["version"].as_i64().unwrap();
    let r =
        post(&app, &format!("/api/v1/tasks/{t1}/move"), &owner, co, json!({ "version": v1, "status": "done" })).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert!(r.body["completed_at"].is_string());
    let r =
        post(&app, &format!("/api/v1/tasks/{t2}/move"), &owner, co, json!({ "version": v2, "status": "done" })).await;
    assert_eq!(r.status, StatusCode::OK, "unblocked now: {:?}", r.body);

    let r = get(&app, &format!("/api/v1/tasks/board?project_id={project}"), &owner, co).await;
    let cols = r.body["columns"].as_array().unwrap();
    assert_eq!(cols.len(), 4);
    assert_eq!(cols[3]["status"], "done");
    assert_eq!(cols[3]["count"], 2, "{:?}", r.body);

    // Checklist and comments.
    let r =
        post(&app, &format!("/api/v1/tasks/{t1}/checklist"), &member.token, co, json!({ "body": "Hero image" })).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let item = r.body[0]["id"].as_str().unwrap().to_owned();
    let r = send(
        &app,
        Method::PATCH,
        &format!("/api/v1/checklist-items/{item}"),
        &member.token,
        co,
        json!({ "done": true }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body[0]["done"], true);
    let r =
        post(&app, &format!("/api/v1/tasks/{t1}/comments"), &member.token, co, json!({ "body": "Looks good" })).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);

    // A repeating task: finishing it creates the next occurrence.
    let r = post(
        &app,
        "/api/v1/tasks",
        &owner,
        co,
        json!({
            "title": "Weekly backup check", "project_id": project, "due_date": "2027-01-04",
            "recurrence": { "freq": "weekly", "interval": 1 }
        }),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let rec = uid(&r);
    let r =
        post(&app, &format!("/api/v1/tasks/{rec}/checklist"), &owner, co, json!({ "body": "Restore one file" })).await;
    assert_eq!(r.status, StatusCode::CREATED);
    let rv = get(&app, &format!("/api/v1/tasks/{rec}"), &owner, co).await.body["version"].as_i64().unwrap();
    let r = send(
        &app,
        Method::PATCH,
        &format!("/api/v1/tasks/{rec}"),
        &owner,
        co,
        json!({ "version": rv, "status": "done" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let next = r.body["next_task_id"].as_str().expect("next occurrence").to_owned();
    let r = get(&app, &format!("/api/v1/tasks/{next}"), &owner, co).await;
    assert_eq!(r.body["due_date"], "2027-01-11");
    assert_eq!(r.body["status"], "todo");
    assert_eq!(r.body["recurrence_parent_id"], rec.as_str());
    assert_eq!(r.body["checklist"][0]["body"], "Restore one file");
    assert_eq!(r.body["checklist"][0]["done"], false);

    // Timers: one running per person; starting another stops the first.
    let r = post(&app, &format!("/api/v1/tasks/{next}/timer"), &member.token, co, json!({})).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let r = get(&app, "/api/v1/timer", &member.token, co).await;
    assert_eq!(r.body["task_id"], next.as_str());
    let r = get(&app, &format!("/api/v1/tasks/{next}"), &member.token, co).await;
    assert_eq!(r.body["status"], "in_progress", "starting a timer starts the task");
    let r = post(&app, &format!("/api/v1/tasks/{t1}/timer"), &member.token, co, json!({})).await;
    assert_eq!(r.status, StatusCode::CREATED);
    let r = get(&app, "/api/v1/timer", &member.token, co).await;
    assert_eq!(r.body["task_id"], t1.as_str());
    let r = post(&app, "/api/v1/timer/stop", &member.token, co, json!({})).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["running"], false);
    let r = post(&app, "/api/v1/timer/stop", &member.token, co, json!({})).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = get(&app, "/api/v1/timer", &member.token, co).await;
    assert!(r.body.is_null());

    // Manual entries and the timesheet.
    let today = chrono::Utc::now().date_naive();
    let r = post(
        &app,
        "/api/v1/time-entries",
        &member.token,
        co,
        json!({ "task_id": t1, "date": today, "minutes": 90, "note": "Layout" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let entry = uid(&r);
    let r =
        post(&app, "/api/v1/time-entries", &member.token, co, json!({ "task_id": t1, "date": today, "minutes": 2000 }))
            .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r =
        post(&app, "/api/v1/time-entries", &outsider.token, co, json!({ "task_id": t1, "date": today, "minutes": 10 }))
            .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "cannot log time on an invisible task");
    let r = send(
        &app,
        Method::PATCH,
        &format!("/api/v1/time-entries/{entry}"),
        &outsider.token,
        co,
        json!({ "version": 1, "minutes": 5 }),
    )
    .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "only your own entries: {:?}", r.body);
    let r = send(
        &app,
        Method::PATCH,
        &format!("/api/v1/time-entries/{entry}"),
        &member.token,
        co,
        json!({ "version": 1, "minutes": 75 }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["minutes"], 75);
    let r = get(&app, "/api/v1/time-entries", &member.token, co).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert!(r.body["total_minutes"].as_i64().unwrap() >= 75, "{:?}", r.body);
    let r = get(&app, "/api/v1/time-entries?user=all", &member.token, co).await;
    assert_eq!(r.body["can_view_others"], false);
    assert!(
        r.body["data"].as_array().unwrap().iter().all(|e| e["user_id"] == member.user.as_str()),
        "without time.view only your own time is listed"
    );
    let r = get(&app, "/api/v1/time-entries?user=all", &owner, co).await;
    assert_eq!(r.status, StatusCode::OK);
    let r = get(&app, &format!("/api/v1/tasks/{t1}"), &owner, co).await;
    assert!(r.body["logged_minutes"].as_i64().unwrap() >= 75);

    // Summary and timeline.
    let r = get(&app, "/api/v1/work/summary", &member.token, co).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let r = get(&app, &format!("/api/v1/projects/{project}/timeline"), &member.token, co).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["dependencies"].as_array().unwrap().len(), 1);

    // Milestones.
    let r = post(
        &app,
        &format!("/api/v1/projects/{project}/milestones"),
        &owner,
        co,
        json!({ "name": "Launch", "due_date": "2027-02-01" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);

    // Outsider cannot edit; deleting the project hides its tasks.
    let r = send(&app, Method::DELETE, &format!("/api/v1/projects/{project}"), &member.token, co, json!({})).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = call(&app, Method::DELETE, &format!("/api/v1/projects/{project}"), &owner, co, None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{:?}", r.body);
    let r = get(&app, &format!("/api/v1/tasks/{t1}"), &owner, co).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}
