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
    let owner = crm_api::db::connect(&owner_url, 4).await.expect("owner connect");
    crm_api::db::MIGRATOR.run(&owner).await.expect("migrations");
    let app = crm_api::db::connect(&app_url, 4).await.expect("app connect");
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
