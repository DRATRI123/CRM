//! Principal loading and the permission catalog against a real database.

mod common;

use std::collections::BTreeSet;

use crm_api::{
    authz::{self, RecordAttrs, Scope, catalog},
    db::{TenantContext, TenantTx},
    error::AppError,
};
use uuid::Uuid;

#[tokio::test]
async fn catalog_matches_database() {
    let Some(db) = common::setup().await else { return };
    let rows: Vec<(String, String, String, String, bool)> =
        sqlx::query_as("SELECT key, module, resource, action, is_sensitive FROM permissions")
            .fetch_all(&db.app)
            .await
            .unwrap();
    let in_db: BTreeSet<_> = rows.into_iter().collect();
    let in_code: BTreeSet<_> = catalog::ALL
        .iter()
        .map(|p| {
            (p.key.to_owned(), p.module.to_owned(), p.resource.to_owned(), p.action.as_str().to_owned(), p.is_sensitive)
        })
        .collect();
    assert_eq!(in_db, in_code, "permission catalog drift: add a migration or update catalog.rs");
}

async fn role_with(db: &common::TestDb, company: Uuid, name: &str, grants: &[(&str, &str)]) -> Uuid {
    let role = Uuid::now_v7();
    sqlx::query("INSERT INTO roles (id, company_id, name) VALUES ($1, $2, $3)")
        .bind(role)
        .bind(company)
        .bind(name)
        .execute(&db.owner)
        .await
        .unwrap();
    for (key, scope) in grants {
        sqlx::query(
            "INSERT INTO role_permissions (company_id, role_id, permission_key, scope) VALUES ($1, $2, $3, $4)",
        )
        .bind(company)
        .bind(role)
        .bind(key)
        .bind(scope)
        .execute(&db.owner)
        .await
        .unwrap();
    }
    role
}

async fn assign(db: &common::TestDb, company: Uuid, membership: Uuid, role: Uuid, branch: Option<Uuid>) {
    sqlx::query("INSERT INTO membership_roles (company_id, membership_id, role_id, branch_id) VALUES ($1, $2, $3, $4)")
        .bind(company)
        .bind(membership)
        .bind(role)
        .bind(branch)
        .execute(&db.owner)
        .await
        .unwrap();
}

#[tokio::test]
async fn principal_gets_grants_from_assigned_roles_in_that_company_only() {
    let Some(db) = common::setup().await else { return };
    let (a, b, u) = (common::company(&db).await, common::company(&db).await, common::user(&db).await);
    let m_a = common::membership(&db, a, u, false).await;
    let m_b = common::membership(&db, b, u, false).await;
    let viewer = role_with(&db, a, "Viewer", &[("company.branches.view", "company")]).await;
    let admin_b = role_with(&db, b, "Admin", &[("company.branches.delete", "company")]).await;
    assign(&db, a, m_a, viewer, None).await;
    assign(&db, b, m_b, admin_b, None).await;

    let mut tx = TenantTx::begin(&db.app, TenantContext::new(u, a)).await.unwrap();
    let p = authz::load_principal(tx.conn(), u, a).await.unwrap();
    assert_eq!(p.membership_id, m_a);
    assert!(p.require(&catalog::COMPANY_BRANCHES_VIEW).is_ok());
    // Admin in company B must not carry over into company A.
    assert!(p.require(&catalog::COMPANY_BRANCHES_DELETE).is_err());
}

#[tokio::test]
async fn branch_restricted_role_and_team_hierarchy() {
    let Some(db) = common::setup().await else { return };
    let a = common::company(&db).await;
    let (boss, lead, dev) = (common::user(&db).await, common::user(&db).await, common::user(&db).await);
    let m_boss = common::membership(&db, a, boss, false).await;
    let m_lead = common::membership(&db, a, lead, false).await;
    let m_dev = common::membership(&db, a, dev, false).await;
    for (m, mgr) in [(m_lead, m_boss), (m_dev, m_lead)] {
        sqlx::query("UPDATE company_memberships SET reports_to_id = $2 WHERE id = $1")
            .bind(m)
            .bind(mgr)
            .execute(&db.owner)
            .await
            .unwrap();
    }
    let surat = common::branch(&db, a, "SURAT").await;
    let role =
        role_with(&db, a, "Branch manager", &[("company.members.edit", "team"), ("company.branches.edit", "company")])
            .await;
    assign(&db, a, m_boss, role, Some(surat)).await;

    let mut tx = TenantTx::begin(&db.app, TenantContext::new(boss, a)).await.unwrap();
    let p = authz::load_principal(tx.conn(), boss, a).await.unwrap();
    let mut team = p.team_user_ids.clone();
    team.sort();
    let mut expected = vec![lead, dev];
    expected.sort();
    assert_eq!(team, expected, "indirect reports are part of the team");

    let d = p.decide(&catalog::COMPANY_BRANCHES_EDIT);
    assert!(d.permits(&p, &RecordAttrs { branch_id: Some(surat), ..Default::default() }));
    assert!(!d.permits(&p, &RecordAttrs { branch_id: Some(Uuid::now_v7()), ..Default::default() }));
    assert!(matches!(d, authz::AccessDecision::Allowed(ref c) if c[0].scope == Scope::Company));
}

#[tokio::test]
async fn non_member_or_suspended_is_forbidden() {
    let Some(db) = common::setup().await else { return };
    let (a, outsider, suspended) = (common::company(&db).await, common::user(&db).await, common::user(&db).await);
    let m = common::membership(&db, a, suspended, true).await;
    sqlx::query("UPDATE company_memberships SET status = 'suspended' WHERE id = $1")
        .bind(m)
        .execute(&db.owner)
        .await
        .unwrap();
    for u in [outsider, suspended] {
        let mut tx = TenantTx::begin(&db.app, TenantContext::new(u, a)).await.unwrap();
        let err = authz::load_principal(tx.conn(), u, a).await.unwrap_err();
        assert!(matches!(err, AppError::Forbidden(_)));
    }
}
