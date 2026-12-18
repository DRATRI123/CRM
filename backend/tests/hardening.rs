//! Phase 12a: idempotency keys, metrics, audit partitions and retention,
//! and encryption key rotation.

mod common;

use std::sync::Arc;

use axum::{
    body::Body,
    http::{HeaderMap, Method, Request, StatusCode, header},
};
use common::TestApp;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use uuid::Uuid;

const PW: &str = "Saffron-Ledger-24";

async fn company(app: &TestApp, token: &str, name: &str) -> Uuid {
    let r = app.post("/api/v1/companies", json!({ "name": name }), Some(token)).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    r.body["id"].as_str().unwrap().parse().unwrap()
}

async fn send(
    router: &axum::Router,
    method: Method,
    uri: &str,
    headers: &[(&str, String)],
    body: Option<Value>,
) -> (StatusCode, HeaderMap, Value, String) {
    let mut b = Request::builder().method(method).uri(uri);
    for (k, v) in headers {
        b = b.header(*k, v);
    }
    let req = match body {
        Some(v) => b.header(header::CONTENT_TYPE, "application/json").body(Body::from(v.to_string())).unwrap(),
        None => b.body(Body::empty()).unwrap(),
    };
    let res = router.clone().oneshot(req).await.unwrap();
    let (parts, body) = res.into_parts();
    let bytes = body.collect().await.unwrap().to_bytes();
    let text = String::from_utf8_lossy(&bytes).into_owned();
    (parts.status, parts.headers, serde_json::from_slice(&bytes).unwrap_or(Value::Null), text)
}

#[tokio::test]
async fn retried_writes_with_an_idempotency_key_happen_once() {
    let Some(app) = common::app().await else { return };
    let (_, token, _) = app.signup(PW).await;
    let co = company(&app, &token, "Idempotent Ayurveda").await;
    let auth = |key: &str| {
        vec![
            ("authorization", format!("Bearer {token}")),
            ("x-company-id", co.to_string()),
            ("idempotency-key", key.to_owned()),
        ]
    };
    let key = format!("lead-{}", Uuid::new_v4());
    let body = json!({ "full_name": "Ravi Joshi", "email": "ravi.idem@example.com" });

    let (s1, h1, b1, _) = send(&app.router, Method::POST, "/api/v1/leads", &auth(&key), Some(body.clone())).await;
    assert_eq!(s1, StatusCode::CREATED, "{b1:?}");
    assert!(h1.get("idempotent-replayed").is_none());
    let (s2, h2, b2, _) = send(&app.router, Method::POST, "/api/v1/leads", &auth(&key), Some(body.clone())).await;
    assert_eq!(s2, StatusCode::CREATED);
    assert_eq!(h2.get("idempotent-replayed").unwrap(), "true");
    assert_eq!(b1["id"], b2["id"], "the retry returns the first lead");
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM leads WHERE company_id = $1 AND full_name = 'Ravi Joshi'")
        .bind(co)
        .fetch_one(&app.db.owner)
        .await
        .unwrap();
    assert_eq!(n, 1, "only one lead exists");

    // The same key for a different request is refused.
    let (s, _, b, _) =
        send(&app.router, Method::POST, "/api/v1/leads", &auth(&key), Some(json!({ "full_name": "Other" }))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{b:?}");

    // Validation errors are remembered too (the answer would not change)...
    let bad = format!("bad-{}", Uuid::new_v4());
    let (s, _, _, _) = send(&app.router, Method::POST, "/api/v1/leads", &auth(&bad), Some(json!({}))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (_, h, _, _) = send(&app.router, Method::POST, "/api/v1/leads", &auth(&bad), Some(json!({}))).await;
    assert_eq!(h.get("idempotent-replayed").unwrap(), "true");

    // ... and keys belong to the caller: another person's identical request runs.
    let (_, other, _) = app.signup(PW).await;
    let co2 = company(&app, &other, "Other Idempotent").await;
    let headers =
        vec![("authorization", format!("Bearer {other}")), ("x-company-id", co2.to_string()), ("idempotency-key", key)];
    let (s, h, b, _) = send(&app.router, Method::POST, "/api/v1/leads", &headers, Some(body)).await;
    assert_eq!(s, StatusCode::CREATED, "{b:?}");
    assert!(h.get("idempotent-replayed").is_none());
    assert_ne!(b["id"], b1["id"]);

    // Malformed keys are rejected; reads ignore the header.
    let (s, _, _, _) = send(&app.router, Method::POST, "/api/v1/leads", &auth(&"x".repeat(300)), Some(json!({}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _, _, _) = send(&app.router, Method::GET, "/api/v1/leads", &auth("anything"), None).await;
    assert_eq!(s, StatusCode::OK);
}

#[tokio::test]
async fn metrics_label_routes_and_are_protected() {
    let Some(app) = common::app().await else { return };
    let (_, token, _) = app.signup(PW).await;
    let co = company(&app, &token, "Metrics Ayurveda").await;
    let lead = app
        .call(
            Method::POST,
            "/api/v1/leads",
            Some(json!({ "full_name": "Meera Desai" })),
            common::Req { bearer: Some(&token), company: Some(co), ..Default::default() },
        )
        .await;
    let id = lead.body["id"].as_str().unwrap().to_owned();
    app.call(
        Method::GET,
        &format!("/api/v1/leads/{id}"),
        None,
        common::Req { bearer: Some(&token), company: Some(co), ..Default::default() },
    )
    .await;

    // Open in test/development without a token.
    let (s, h, _, text) = send(&app.router, Method::GET, "/metrics", &[], None).await;
    assert_eq!(s, StatusCode::OK);
    assert!(h.get(header::CONTENT_TYPE).unwrap().to_str().unwrap().starts_with("text/plain"));
    assert!(text.contains(r#"route="/api/v1/leads/{id}""#), "route templates, not ids");
    assert!(!text.contains(&id), "never raw ids");
    assert!(text.contains("http_request_duration_seconds_bucket"));
    assert!(text.contains(r#"crm_queue_depth{queue="webhook_deliveries"}"#));
    assert!(text.contains("crm_database_up 1"));

    // With a token configured, only that token may scrape.
    let mut cfg = (*app.state.config).clone();
    cfg.metrics_token = Some("metrics-token-0123456789abcdef".into());
    let state = crm_api::AppState { config: Arc::new(cfg), ..app.state.clone() };
    let router = crm_api::router(state);
    let (s, ..) = send(&router, Method::GET, "/metrics", &[], None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, ..) = send(&router, Method::GET, "/metrics", &[("authorization", "Bearer wrong".into())], None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, ..) = send(
        &router,
        Method::GET,
        "/metrics",
        &[("authorization", "Bearer metrics-token-0123456789abcdef".into())],
        None,
    )
    .await;
    assert_eq!(s, StatusCode::OK);
}

#[tokio::test]
async fn audit_log_is_partitioned_by_month_and_pruned_per_company() {
    let Some(app) = common::app().await else { return };
    let (_, token, _) = app.signup(PW).await;
    let short = company(&app, &token, "Short Memory Co").await;
    let long = company(&app, &token, "Long Memory Co").await;
    let owner = &app.db.owner;

    // Today's entries land in this month's partition.
    let part: String = sqlx::query_scalar(
        "SELECT tableoid::regclass::text FROM audit_logs WHERE company_id = $1 ORDER BY occurred_at DESC LIMIT 1",
    )
    .bind(short)
    .fetch_one(owner)
    .await
    .unwrap();
    let month: String = sqlx::query_scalar("SELECT 'audit_logs_' || to_char(now() AT TIME ZONE 'UTC', 'YYYY_MM')")
        .fetch_one(owner)
        .await
        .unwrap();
    assert_eq!(part, month);
    let ahead: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_inherits WHERE inhparent = 'audit_logs'::regclass
            AND inhrelid::regclass::text > 'audit_logs_' || to_char(now() AT TIME ZONE 'UTC', 'YYYY_MM')",
    )
    .fetch_one(owner)
    .await
    .unwrap();
    assert!(ahead >= 3, "the next months exist before they are needed ({ahead})");

    // Old entries: one past the short retention, one within the long one.
    let opts = common::Req { bearer: Some(&token), company: Some(short), ..Default::default() };
    let profile = app.call(Method::GET, "/api/v1/company", None, opts.clone()).await;
    assert_eq!(profile.body["audit_retention_days"], 2555);
    let version = profile.body["version"].clone();
    let r = app
        .call(
            Method::PATCH,
            "/api/v1/company",
            Some(json!({ "version": version, "audit_retention_days": 30 })),
            opts.clone(),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{:?}", r.body);
    let r = app
        .call(Method::PATCH, "/api/v1/company", Some(json!({ "version": version, "audit_retention_days": 365 })), opts)
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["audit_retention_days"], 365);
    for (co, days) in [(short, 400), (long, 400), (short, 30)] {
        sqlx::query(
            "INSERT INTO audit_logs (company_id, actor_type, action, resource_type, occurred_at)
             VALUES ($1, 'system', 'test.old', 'company', now() - make_interval(days => $2))",
        )
        .bind(co)
        .bind(days)
        .execute(owner)
        .await
        .unwrap();
    }
    // The runtime role runs housekeeping; it can prune but not read across companies.
    let removed: i64 = sqlx::query_scalar("SELECT app_prune_audit_logs()").fetch_one(&app.db.app).await.unwrap();
    assert!(removed >= 1);
    let left = |co: Uuid| async move {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM audit_logs WHERE company_id = $1 AND action = 'test.old'")
            .bind(co)
            .fetch_one(owner)
            .await
            .unwrap()
    };
    assert_eq!(left(short).await, 1, "the 30-day entry stays, the 400-day one goes");
    assert_eq!(left(long).await, 1, "default retention is seven years");

    // An old month gets its own partition and its rows move out of the default one.
    sqlx::query("SELECT app_ensure_audit_partitions(0, now() - interval '400 days')")
        .execute(&app.db.app)
        .await
        .unwrap();
    let part: String = sqlx::query_scalar(
        "SELECT tableoid::regclass::text FROM audit_logs WHERE company_id = $1 AND action = 'test.old'",
    )
    .bind(long)
    .fetch_one(owner)
    .await
    .unwrap();
    assert_ne!(part, "audit_logs_default");
    let again: i32 = sqlx::query_scalar("SELECT app_ensure_audit_partitions(3)").fetch_one(&app.db.app).await.unwrap();
    assert_eq!(again, 0, "idempotent");

    // The runtime role still cannot change or delete history directly.
    let denied = sqlx::query("DELETE FROM audit_logs").execute(&app.db.app).await;
    assert!(denied.is_err());
}

#[tokio::test]
async fn rotating_the_data_key_keeps_secrets_readable() {
    let Some(app) = common::app().await else { return };
    let (_, token, _) = app.signup(PW).await;
    let co = company(&app, &token, "Rotation Ayurveda").await;
    let r = app
        .call(
            Method::POST,
            "/api/v1/webhooks",
            Some(json!({ "name": "Sync", "url": "https://example.com/hook", "events": ["lead.created"] })),
            common::Req { bearer: Some(&token), company: Some(co), ..Default::default() },
        )
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let id: Uuid = r.body["webhook"]["id"].as_str().unwrap().parse().unwrap();
    let secret = r.body["secret"].as_str().unwrap().to_owned();
    let (blob, key_id): (Vec<u8>, Option<String>) =
        sqlx::query_as("SELECT secret_enc, key_id FROM webhooks WHERE id = $1")
            .bind(id)
            .fetch_one(&app.db.owner)
            .await
            .unwrap();
    let old = app.state.config.auth.clone();
    assert_eq!(key_id.as_deref(), Some(old.data_key_id.as_str()));

    // A new current key, the old one kept as previous: old values still open.
    let mut new = old.clone();
    new.data_key = [7u8; 32];
    new.data_key_id = "k-rotation-test".into();
    new.previous_keys = vec![(old.data_key_id.clone(), old.data_key)];
    assert_eq!(new.open(key_id.as_deref(), &blob).unwrap(), secret.as_bytes());
    assert_eq!(new.open(None, &blob).unwrap(), secret.as_bytes(), "unknown key id: every key is tried");
    let resealed = new.seal(secret.as_bytes());
    let mut only_new = new.clone();
    only_new.previous_keys.clear();
    assert!(only_new.open(None, &blob).is_err(), "the old key is really needed for old values");
    assert_eq!(only_new.open(Some("k-rotation-test"), &resealed).unwrap(), secret.as_bytes());
    assert!(old.open(None, &resealed).is_err());

    // Previous keys are parsed strictly.
    assert!(crm_api::config::parse_previous_keys("k1:AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=").is_ok());
    assert!(crm_api::config::parse_previous_keys("k1:short").is_err());
    assert!(crm_api::config::parse_previous_keys("bad id:AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=").is_err());
    assert!(
        crm_api::config::parse_previous_keys(
            "k1:AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=,k1:AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8="
        )
        .is_err()
    );
}

#[tokio::test]
async fn company_wide_scope_checks_fold_away() {
    let Some(app) = common::app().await else { return };
    let owner = &app.db.owner;
    let plan = |filter: Value| async move {
        let rows: Vec<String> = sqlx::query_scalar(
            "EXPLAIN SELECT id FROM leads l WHERE app_scope_permits($1, l.owner_user_id, l.branch_id, l.department_id)",
        )
        .bind(filter)
        .fetch_all(owner)
        .await
        .unwrap();
        rows.join("\n")
    };
    let entry = |scope: &str, branch: Option<Uuid>, users: Vec<Uuid>| {
        json!({ "scope": scope, "restrict_branch": branch, "restrict_department": null,
                "home_branch": null, "home_department": null, "users": users })
    };
    let wide = plan(json!([entry("own", None, vec![Uuid::new_v4()]), entry("company", None, vec![])])).await;
    assert!(!wide.contains("Filter"), "company-wide access needs no per-row check:\n{wide}");
    let narrow = plan(json!([entry("company", Some(Uuid::new_v4()), vec![])])).await;
    assert!(narrow.contains("Filter"), "a branch-restricted coverage is still checked:\n{narrow}");

    // Same answers as before for each kind of coverage.
    let me = Uuid::new_v4();
    let branch = Uuid::new_v4();
    for (filter, owner_id, row_branch, expected) in [
        (json!([entry("company", None, vec![])]), None, None, true),
        (json!([entry("company", Some(branch), vec![])]), None, Some(branch), true),
        (json!([entry("company", Some(branch), vec![])]), None, Some(Uuid::new_v4()), false),
        (json!([entry("own", None, vec![me])]), Some(me), None, true),
        (json!([entry("own", None, vec![me])]), Some(Uuid::new_v4()), None, false),
        (json!([]), Some(me), None, false),
    ] {
        let got: bool = sqlx::query_scalar("SELECT app_scope_permits($1, $2, $3, NULL)")
            .bind(&filter)
            .bind(owner_id)
            .bind(row_branch)
            .fetch_one(owner)
            .await
            .unwrap();
        assert_eq!(got, expected, "{filter}");
    }
}

#[tokio::test]
async fn operational_logs_expire_after_180_days() {
    let Some(app) = common::app().await else { return };
    let owner = &app.db.owner;
    let marker = format!("retention-{}@example.test", Uuid::new_v4());
    for days in [200, 10] {
        sqlx::query(
            "INSERT INTO login_events (id, email_attempted, success, occurred_at)
             VALUES (gen_random_uuid(), $1, false, now() - make_interval(days => $2))",
        )
        .bind(&marker)
        .bind(days)
        .execute(owner)
        .await
        .unwrap();
    }
    let (logins, _runs): (i64, i64) =
        sqlx::query_as("SELECT * FROM app_prune_operational_logs()").fetch_one(owner).await.unwrap();
    assert!(logins >= 1);
    let left: Vec<f64> = sqlx::query_scalar(
        "SELECT extract(day FROM now() - occurred_at)::float8 FROM login_events WHERE email_attempted = $1",
    )
    .bind(&marker)
    .fetch_all(owner)
    .await
    .unwrap();
    assert_eq!(left.len(), 1, "only the recent sign-in attempt is kept");
    assert!(left[0] < 180.0);
}
