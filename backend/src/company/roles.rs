//! Roles of the active company (read side; the role editor arrives with
//! the permissions phase) and the anti-escalation rule for assigning them.

use std::collections::{HashMap, HashSet};

use axum::Json;
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use super::CompanyCtx;
use crate::{
    authz::{Principal, catalog, catalog::COMPANY_ROLES_VIEW},
    error::AppResult,
};

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct Role {
    pub id: Uuid,
    pub name: String,
    pub description: Option<String>,
    /// `admin`, `manager`, `employee` for system roles.
    pub template_key: Option<String>,
    pub is_system: bool,
    pub member_count: i64,
    pub permission_count: i64,
    /// Whether the caller may give this role to someone (or take it away).
    #[sqlx(skip)]
    pub assignable: bool,
}

/// May `who` hand out or take away a role with these permission keys?
/// Owners may assign anything; everyone else only roles whose every
/// permission they hold themselves, so nobody can grant more than they have.
pub fn can_assign(who: &Principal, permission_keys: &[String]) -> bool {
    who.is_owner || permission_keys.iter().all(|k| catalog::find(k).is_some_and(|p| who.decide(p).is_allowed()))
}

/// Permission keys of each role in the company.
pub async fn role_permissions(ctx: &mut CompanyCtx) -> AppResult<HashMap<Uuid, Vec<String>>> {
    let rows: Vec<(Uuid, String)> =
        sqlx::query_as("SELECT role_id, permission_key FROM role_permissions").fetch_all(ctx.tx.conn()).await?;
    let mut map: HashMap<Uuid, Vec<String>> = HashMap::new();
    for (role, key) in rows {
        map.entry(role).or_default().push(key);
    }
    Ok(map)
}

/// The roles the caller may assign.
pub async fn assignable(ctx: &mut CompanyCtx) -> AppResult<HashSet<Uuid>> {
    let perms = role_permissions(ctx).await?;
    let ids: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM roles").fetch_all(ctx.tx.conn()).await?;
    Ok(ids
        .into_iter()
        .filter(|id| can_assign(&ctx.principal, perms.get(id).map(Vec::as_slice).unwrap_or(&[])))
        .collect())
}

/// Roles in the active company.
#[utoipa::path(get, path = "/api/v1/roles", tag = "organisation", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 200, body = Vec<Role>), (status = 403)))]
pub async fn list(mut ctx: CompanyCtx) -> AppResult<Json<Vec<Role>>> {
    ctx.principal.require(&COMPANY_ROLES_VIEW)?;
    let mut roles: Vec<Role> = sqlx::query_as(
        "SELECT r.id, r.name, r.description, r.template_key, r.is_system,
                (SELECT count(DISTINCT mr.membership_id) FROM membership_roles mr
                   JOIN company_memberships m ON m.id = mr.membership_id AND m.status = 'active'
                  WHERE mr.role_id = r.id) AS member_count,
                (SELECT count(*) FROM role_permissions rp WHERE rp.role_id = r.id) AS permission_count
           FROM roles r
          ORDER BY r.is_system DESC, (SELECT sort_order FROM role_templates t WHERE t.key = r.template_key), r.name",
    )
    .fetch_all(ctx.tx.conn())
    .await?;
    let ok = assignable(&mut ctx).await?;
    for r in &mut roles {
        r.assignable = ok.contains(&r.id);
    }
    ctx.commit().await?;
    Ok(Json(roles))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::authz::{Grant, Scope};

    fn who(keys: &[&str]) -> Principal {
        Principal {
            user_id: Uuid::now_v7(),
            company_id: Uuid::now_v7(),
            membership_id: Uuid::now_v7(),
            is_owner: false,
            branch_id: None,
            department_id: None,
            team_user_ids: vec![],
            grants: keys
                .iter()
                .map(|k| Grant { permission_key: (*k).into(), scope: Scope::Own, branch_id: None, department_id: None })
                .collect(),
        }
    }

    #[test]
    fn cannot_assign_more_than_you_hold() {
        let p = who(&["company.members.view", "company.branches.view"]);
        assert!(can_assign(&p, &["company.members.view".into()]));
        assert!(!can_assign(&p, &["company.members.view".into(), "company.roles.edit".into()]));
        assert!(!can_assign(&p, &["not.a.permission".into()]));
        let mut owner = who(&[]);
        owner.is_owner = true;
        assert!(can_assign(&owner, &["company.roles.edit".into()]));
    }
}
