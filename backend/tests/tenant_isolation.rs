//! Proves that PostgreSQL Row-Level Security isolates companies for the
//! runtime role, independent of any application-level filtering.

mod common;

use crm_api::{
    audit::{self, AuditEvent},
    db::{TenantContext, TenantTx},
};
use uuid::Uuid;

fn is_rls_violation(e: &sqlx::Error) -> bool {
    matches!(e, sqlx::Error::Database(d) if d.code().as_deref() == Some("42501"))
}

#[tokio::test]
async fn tenant_rows_are_invisible_across_companies() {
    let Some(db) = common::setup().await else { return };
    let (a, b, u) = (common::company(&db).await, common::company(&db).await, common::user(&db).await);
    common::membership(&db, a, u, false).await;
    common::membership(&db, b, u, false).await;
    let branch_a = common::branch(&db, a, "A1").await;
    let branch_b = common::branch(&db, b, "B1").await;

    let mut tx = TenantTx::begin(&db.app, TenantContext::new(u, a)).await.unwrap();
    // Deliberately NO `WHERE company_id = …`: RLS alone must filter.
    let ids: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM branches WHERE id = ANY($1)")
        .bind(vec![branch_a, branch_b])
        .fetch_all(tx.conn())
        .await
        .unwrap();
    assert_eq!(ids, vec![branch_a]);

    // Updating another company's row silently affects nothing.
    let n = sqlx::query("UPDATE branches SET name = 'hijacked' WHERE id = $1")
        .bind(branch_b)
        .execute(tx.conn())
        .await
        .unwrap()
        .rows_affected();
    assert_eq!(n, 0);
    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn cannot_write_rows_into_another_company() {
    let Some(db) = common::setup().await else { return };
    let (a, b, u) = (common::company(&db).await, common::company(&db).await, common::user(&db).await);
    common::membership(&db, a, u, false).await;

    let mut tx = TenantTx::begin(&db.app, TenantContext::new(u, a)).await.unwrap();
    let err = sqlx::query("INSERT INTO branches (company_id, name, code) VALUES ($1, 'Sneaky', 'X')")
        .bind(b)
        .execute(tx.conn())
        .await
        .unwrap_err();
    assert!(is_rls_violation(&err), "expected RLS violation, got {err:?}");
}

#[tokio::test]
async fn no_tenant_context_sees_nothing() {
    let Some(db) = common::setup().await else { return };
    let a = common::company(&db).await;
    let br = common::branch(&db, a, "HQ").await;

    let mut tx = TenantTx::begin(&db.app, TenantContext::default()).await.unwrap();
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM branches WHERE id = $1").bind(br).fetch_one(tx.conn()).await.unwrap();
    assert_eq!(count, 0);
    let companies: i64 =
        sqlx::query_scalar("SELECT count(*) FROM companies WHERE id = $1").bind(a).fetch_one(tx.conn()).await.unwrap();
    assert_eq!(companies, 0);
}

#[tokio::test]
async fn company_switcher_lists_only_active_memberships() {
    let Some(db) = common::setup().await else { return };
    let (a, b, c, u) =
        (common::company(&db).await, common::company(&db).await, common::company(&db).await, common::user(&db).await);
    common::membership(&db, a, u, true).await;
    let m_b = common::membership(&db, b, u, false).await;
    sqlx::query("UPDATE company_memberships SET status = 'suspended' WHERE id = $1")
        .bind(m_b)
        .execute(&db.owner)
        .await
        .unwrap();

    let mut tx = TenantTx::begin(&db.app, TenantContext::user_only(u)).await.unwrap();
    let visible: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM companies WHERE id = ANY($1) ORDER BY id")
        .bind(vec![a, b, c])
        .fetch_all(tx.conn())
        .await
        .unwrap();
    assert_eq!(visible, vec![a], "suspended (b) and unrelated (c) companies must be hidden");
}

#[tokio::test]
async fn runtime_role_cannot_create_companies_or_users_directly() {
    let Some(db) = common::setup().await else { return };
    let u = common::user(&db).await;
    let mut tx = TenantTx::begin(&db.app, TenantContext::user_only(u)).await.unwrap();
    let err = sqlx::query("INSERT INTO companies (name, slug) VALUES ('Rogue', 'rogue-co')")
        .execute(tx.conn())
        .await
        .unwrap_err();
    assert!(is_rls_violation(&err), "got {err:?}");
}

#[tokio::test]
async fn audit_log_is_append_only_and_tenant_bound() {
    let Some(db) = common::setup().await else { return };
    let (a, b, u) = (common::company(&db).await, common::company(&db).await, common::user(&db).await);
    common::membership(&db, a, u, false).await;

    let mut tx = TenantTx::begin(&db.app, TenantContext::new(u, a)).await.unwrap();
    let id = audit::record(
        tx.conn(),
        &AuditEvent::new("company.branch.created", "branch").company(a).by_user(u).resource(Uuid::now_v7()),
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();

    // Cannot forge an event for another company.
    let mut tx = TenantTx::begin(&db.app, TenantContext::new(u, a)).await.unwrap();
    let err = audit::record(tx.conn(), &AuditEvent::new("x.y", "branch").company(b).by_user(u)).await.unwrap_err();
    assert!(is_rls_violation(&err), "got {err:?}");
    tx.rollback().await.unwrap();

    // Cannot rewrite or delete history.
    for sql in ["UPDATE audit_logs SET action = 'tampered' WHERE id = $1", "DELETE FROM audit_logs WHERE id = $1"] {
        let mut tx = TenantTx::begin(&db.app, TenantContext::new(u, a)).await.unwrap();
        let err = sqlx::query(sql).bind(id).execute(tx.conn()).await.unwrap_err();
        assert!(is_rls_violation(&err), "{sql}: {err:?}");
    }
}

#[tokio::test]
async fn tenant_context_does_not_leak_between_pooled_transactions() {
    let Some(db) = common::setup().await else { return };
    let (a, u) = (common::company(&db).await, common::user(&db).await);
    common::membership(&db, a, u, false).await;
    common::branch(&db, a, "LEAK").await;

    // Single-connection pool forces reuse of the same physical connection.
    let url = std::env::var("TEST_DATABASE_URL").unwrap();
    let pool = crm_api::db::connect(&url, 1).await.unwrap();
    let tx = TenantTx::begin(&pool, TenantContext::new(u, a)).await.unwrap();
    tx.commit().await.unwrap();
    let setting: Option<String> = sqlx::query_scalar("SELECT NULLIF(current_setting('app.company_id', true), '')")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(setting, None);
}
