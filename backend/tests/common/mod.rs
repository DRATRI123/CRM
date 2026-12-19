//! Shared helpers for integration tests that run against a real PostgreSQL.
//!
//! Required env (tests are skipped with a notice if unset):
//! * `TEST_MIGRATION_DATABASE_URL` – owner role (`crm_owner`), used to migrate and seed.
//! * `TEST_DATABASE_URL`           – runtime role (`crm_app`), subject to RLS.
#![allow(dead_code)]

use sqlx::PgPool;
use uuid::Uuid;

pub struct TestDb {
    /// Owner pool: bypasses RLS (table owner). Seeding only.
    pub owner: PgPool,
    /// Runtime pool: exactly what the API uses.
    pub app: PgPool,
}

pub async fn setup() -> Option<TestDb> {
    let (Ok(owner_url), Ok(app_url)) =
        (std::env::var("TEST_MIGRATION_DATABASE_URL"), std::env::var("TEST_DATABASE_URL"))
    else {
        eprintln!("skipping: TEST_MIGRATION_DATABASE_URL / TEST_DATABASE_URL not set");
        return None;
    };
    let owner = crm_api::db::connect(&owner_url, 2).await.expect("owner connect");
    crm_api::db::MIGRATOR.run(&owner).await.expect("migrations");
    let app = crm_api::db::connect(&app_url, 3).await.expect("app connect");
    Some(TestDb { owner, app })
}

fn short() -> String {
    Uuid::now_v7().simple().to_string()[20..].to_owned()
}

pub async fn user(db: &TestDb) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query("INSERT INTO users (id, email, full_name) VALUES ($1, $2, 'Test User')")
        .bind(id)
        .bind(format!("u{}@example.test", short()))
        .execute(&db.owner)
        .await
        .unwrap();
    id
}

pub async fn company(db: &TestDb) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query("INSERT INTO companies (id, name, slug) VALUES ($1, 'Test Co', $2)")
        .bind(id)
        .bind(format!("co-{}", short()))
        .execute(&db.owner)
        .await
        .unwrap();
    id
}

pub async fn membership(db: &TestDb, company: Uuid, user: Uuid, is_owner: bool) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query("INSERT INTO company_memberships (id, company_id, user_id, is_owner) VALUES ($1, $2, $3, $4)")
        .bind(id)
        .bind(company)
        .bind(user)
        .bind(is_owner)
        .execute(&db.owner)
        .await
        .unwrap();
    id
}

pub async fn branch(db: &TestDb, company: Uuid, code: &str) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query("INSERT INTO branches (id, company_id, name, code) VALUES ($1, $2, $3, $3)")
        .bind(id)
        .bind(company)
        .bind(code)
        .execute(&db.owner)
        .await
        .unwrap();
    id
}

// ---------------------------------------------------------------------------
// HTTP harness
// ---------------------------------------------------------------------------

use std::sync::{Arc, Mutex};

use axum::{
    Router,
    body::Body,
    http::{HeaderMap, Method, Request, StatusCode, header},
};
use crm_api::{
    AppState,
    config::Config,
    mail::{Mailer, OutgoingMail},
    rate_limit::RateLimiter,
    router,
};
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;

pub struct TestApp {
    pub router: Router,
    pub db: TestDb,
    pub outbox: Arc<Mutex<Vec<OutgoingMail>>>,
    pub state: AppState,
}

pub async fn app() -> Option<TestApp> {
    let db = setup().await?;
    // SAFETY: every test sets the same values; nothing reads env concurrently in a conflicting way.
    unsafe {
        std::env::set_var("DATABASE_URL", std::env::var("TEST_DATABASE_URL").unwrap());
        std::env::set_var("APP_ENV", "test");
        std::env::set_var("JWT_SECRET", "test-jwt-secret-test-jwt-secret-0123456789");
        std::env::set_var("DATA_ENCRYPTION_KEY", "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=");
    }
    let config = Config::from_env().unwrap();
    let outbox = Arc::new(Mutex::new(Vec::new()));
    let state = AppState {
        pool: db.app.clone(),
        config: Arc::new(config),
        limiter: Arc::new(RateLimiter::memory()),
        mailer: Arc::new(Mailer::Memory(outbox.clone())),
        storage: Arc::new(crm_api::storage::Storage::memory()),
        server: Arc::default(),
    };
    Some(TestApp { router: router(state.clone()), db, outbox, state })
}

pub struct Res {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Value,
}

impl Res {
    /// Value of the refresh cookie set by this response, if any.
    pub fn refresh_cookie(&self) -> Option<String> {
        self.headers.get_all(header::SET_COOKIE).iter().find_map(|v| {
            let s = v.to_str().ok()?;
            let rest = s.strip_prefix("crm_rt=")?;
            let value = rest.split(';').next()?;
            (!value.is_empty()).then(|| value.to_owned())
        })
    }
}

#[derive(Default, Clone)]
pub struct Req<'a> {
    pub bearer: Option<&'a str>,
    pub cookie: Option<&'a str>,
    pub csrf: bool,
    pub company: Option<uuid::Uuid>,
}

impl TestApp {
    pub async fn call(&self, method: Method, uri: &str, body: Option<Value>, opts: Req<'_>) -> Res {
        let mut b = Request::builder().method(method).uri(uri);
        if let Some(t) = opts.bearer {
            b = b.header(header::AUTHORIZATION, format!("Bearer {t}"));
        }
        if let Some(c) = opts.cookie {
            b = b.header(header::COOKIE, format!("crm_rt={c}"));
        }
        if opts.csrf {
            b = b.header("x-csrf-protection", "1");
        }
        if let Some(c) = opts.company {
            b = b.header("x-company-id", c.to_string());
        }
        let req = match body {
            Some(v) => b.header(header::CONTENT_TYPE, "application/json").body(Body::from(v.to_string())).unwrap(),
            None => b.body(Body::empty()).unwrap(),
        };
        let res = self.router.clone().oneshot(req).await.unwrap();
        let (parts, body) = res.into_parts();
        let bytes = body.collect().await.unwrap().to_bytes();
        Res {
            status: parts.status,
            headers: parts.headers,
            body: serde_json::from_slice(&bytes).unwrap_or_else(|_| {
                if bytes.is_empty() { Value::Null } else { Value::String(String::from_utf8_lossy(&bytes).into_owned()) }
            }),
        }
    }

    pub async fn get(&self, uri: &str, bearer: &str) -> Res {
        self.call(Method::GET, uri, None, Req { bearer: Some(bearer), ..Default::default() }).await
    }

    pub async fn post(&self, uri: &str, body: Value, bearer: Option<&str>) -> Res {
        self.call(Method::POST, uri, Some(body), Req { bearer, ..Default::default() }).await
    }

    /// Register a fresh user; returns (email, access token, refresh cookie).
    pub async fn signup(&self, password: &str) -> (String, String, String) {
        let email = format!("user-{}@example.test", short());
        let r = self
            .post(
                "/api/v1/auth/register",
                serde_json::json!({"email": email, "full_name": "Test Person", "password": password}),
                None,
            )
            .await;
        assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
        (email, r.body["access_token"].as_str().unwrap().to_owned(), r.refresh_cookie().unwrap())
    }
}
