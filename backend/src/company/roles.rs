//! Roles of the active company: list, role editor over the permission
//! catalog, and the anti-escalation rules for granting and assigning them.

use std::collections::{HashMap, HashSet};

use axum::{Json, extract::Path, http::StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{CompanyCtx, clean_optional, clean_required, diff, nullable, stale};
use crate::{
    auth::invalid,
    authz::{
        AccessDecision, Permission, Principal, Scope, catalog,
        catalog::{COMPANY_ROLES_CREATE, COMPANY_ROLES_DELETE, COMPANY_ROLES_EDIT, COMPANY_ROLES_VIEW},
    },
    error::{AppError, AppResult},
    http::client::ClientMeta,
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

/// One permission inside a role.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, PartialEq, Eq, sqlx::FromRow)]
pub struct RoleGrant {
    pub key: String,
    /// `own`, `team`, `department`, `branch` or `company`.
    pub scope: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RoleDetail {
    pub id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub template_key: Option<String>,
    pub is_system: bool,
    /// The Administrator role always holds every permission.
    pub locked: bool,
    /// Whether the caller may change this role.
    pub editable: bool,
    pub permissions: Vec<RoleGrant>,
    pub version: i32,
}

/// May `who` put `scope` of this permission into a role? Owners may grant
/// anything; anyone else needs an unrestricted grant at least that broad,
/// so a role can never be made more powerful than its editor.
pub fn can_grant(who: &Principal, permission: &Permission, scope: Scope) -> bool {
    if who.is_owner {
        return true;
    }
    match who.decide(permission) {
        AccessDecision::Denied => false,
        AccessDecision::Allowed(c) => {
            c.iter().any(|c| c.branch_id.is_none() && c.department_id.is_none() && c.scope >= scope)
        }
    }
}

/// Validate a requested permission set: known keys, valid scopes, no
/// duplicates, nothing broader than the caller holds.
fn clean_grants(who: &Principal, grants: &[RoleGrant]) -> AppResult<Vec<RoleGrant>> {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(grants.len());
    for g in grants {
        let p =
            catalog::find(&g.key).ok_or_else(|| invalid("permissions", &format!("unknown permission `{}`", g.key)))?;
        let scope = Scope::parse(&g.scope)
            .ok_or_else(|| invalid("permissions", &format!("`{}` has an unknown scope", g.key)))?;
        if !seen.insert(p.key) {
            return Err(invalid("permissions", &format!("`{}` is listed twice", g.key)));
        }
        if !can_grant(who, p, scope) {
            return Err(AppError::Forbidden(format!("you cannot grant `{}` at {} scope", p.key, g.scope)));
        }
        out.push(RoleGrant { key: p.key.to_owned(), scope: g.scope.clone() });
    }
    out.sort_by(|a, b| a.key.cmp(&b.key));
    Ok(out)
}

async fn grants_of(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<Vec<RoleGrant>> {
    Ok(sqlx::query_as(
        "SELECT permission_key AS key, scope FROM role_permissions WHERE role_id = $1 ORDER BY permission_key",
    )
    .bind(id)
    .fetch_all(ctx.tx.conn())
    .await?)
}

type RoleRow = (Uuid, String, Option<String>, Option<String>, bool, i32);

async fn detail(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<RoleDetail> {
    let row: Option<RoleRow> =
        sqlx::query_as("SELECT id, name, description, template_key, is_system, version FROM roles WHERE id = $1")
            .bind(id)
            .fetch_optional(ctx.tx.conn())
            .await?;
    let (id, name, description, template_key, is_system, version) = row.ok_or(AppError::NotFound)?;
    let permissions = grants_of(ctx, id).await?;
    let locked = is_system && template_key.as_deref() == Some("admin");
    let keys: Vec<String> = permissions.iter().map(|g| g.key.clone()).collect();
    let editable =
        !locked && ctx.principal.decide(&COMPANY_ROLES_EDIT).is_allowed() && can_assign(&ctx.principal, &keys);
    Ok(RoleDetail { id, name, description, template_key, is_system, locked, editable, permissions, version })
}

async fn write_grants(ctx: &mut CompanyCtx, role: Uuid, grants: &[RoleGrant]) -> AppResult<()> {
    sqlx::query("DELETE FROM role_permissions WHERE role_id = $1").bind(role).execute(ctx.tx.conn()).await?;
    let keys: Vec<&str> = grants.iter().map(|g| g.key.as_str()).collect();
    let scopes: Vec<&str> = grants.iter().map(|g| g.scope.as_str()).collect();
    sqlx::query(
        "INSERT INTO role_permissions (company_id, role_id, permission_key, scope)
         SELECT $1, $2, k, s FROM unnest($3::text[], $4::text[]) AS t(k, s)",
    )
    .bind(ctx.company_id())
    .bind(role)
    .bind(&keys)
    .bind(&scopes)
    .execute(ctx.tx.conn())
    .await?;
    Ok(())
}

fn is_unique_violation(e: &sqlx::Error) -> bool {
    e.as_database_error().is_some_and(|d| d.code().as_deref() == Some("23505"))
}

/// One role with its permissions.
#[utoipa::path(get, path = "/api/v1/roles/{id}", tag = "organisation", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    responses((status = 200, body = RoleDetail), (status = 403), (status = 404)))]
pub async fn get(mut ctx: CompanyCtx, Path(id): Path<Uuid>) -> AppResult<Json<RoleDetail>> {
    ctx.principal.require(&COMPANY_ROLES_VIEW)?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateRole {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub permissions: Vec<RoleGrant>,
}

/// Create a custom role.
#[utoipa::path(post, path = "/api/v1/roles", tag = "organisation", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")), request_body = CreateRole,
    responses((status = 201, body = RoleDetail), (status = 403), (status = 422)))]
pub async fn create(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Json(req): Json<CreateRole>,
) -> AppResult<(StatusCode, Json<RoleDetail>)> {
    ctx.principal.require(&COMPANY_ROLES_CREATE)?;
    let name = clean_required("name", &req.name, 100)?;
    let description = clean_optional("description", req.description.as_deref().unwrap_or(""), 500)?;
    let grants = clean_grants(&ctx.principal, &req.permissions)?;
    let id: Uuid =
        match sqlx::query_scalar("INSERT INTO roles (company_id, name, description) VALUES ($1, $2, $3) RETURNING id")
            .bind(ctx.company_id())
            .bind(&name)
            .bind(&description)
            .fetch_one(ctx.tx.conn())
            .await
        {
            Ok(id) => id,
            Err(e) if is_unique_violation(&e) => return Err(invalid("name", "a role with this name already exists")),
            Err(e) => return Err(e.into()),
        };
    write_grants(&mut ctx, id, &grants).await?;
    ctx.audit(&meta, "company.role.created", "role", id, json!({ "name": name, "permissions": grants })).await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(d)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateRole {
    pub version: i32,
    pub name: Option<String>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<String>)]
    pub description: Option<Option<String>>,
    /// Replaces the role's whole permission set.
    pub permissions: Option<Vec<RoleGrant>>,
}

/// Rename a role or change its permissions. The Administrator role is
/// locked; system roles keep their names.
#[utoipa::path(patch, path = "/api/v1/roles/{id}", tag = "organisation", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    request_body = UpdateRole,
    responses((status = 200, body = RoleDetail), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn update(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<UpdateRole>,
) -> AppResult<Json<RoleDetail>> {
    ctx.principal.require(&COMPANY_ROLES_EDIT)?;
    let before = detail(&mut ctx, id).await?;
    if before.locked {
        return Err(AppError::Forbidden("the Administrator role always has every permission".into()));
    }
    if !before.editable {
        return Err(AppError::Forbidden("this role holds permissions you do not have".into()));
    }
    if before.version != req.version {
        return Err(stale());
    }
    let mut changes = serde_json::Map::new();
    let mut name = before.name.clone();
    if let Some(n) = &req.name {
        let n = clean_required("name", n, 100)?;
        if before.is_system && n != before.name {
            return Err(invalid("name", "system roles cannot be renamed"));
        }
        diff(&mut changes, "name", json!(before.name), json!(n));
        name = n;
    }
    let mut description = before.description.clone();
    if let Some(d) = &req.description {
        let d = clean_optional("description", d.as_deref().unwrap_or(""), 500)?;
        diff(&mut changes, "description", json!(before.description), json!(d));
        description = d;
    }
    let n = sqlx::query("UPDATE roles SET name = $2, description = $3 WHERE id = $1 AND version = $4")
        .bind(id)
        .bind(&name)
        .bind(&description)
        .bind(req.version)
        .execute(ctx.tx.conn())
        .await;
    match n {
        Ok(r) if r.rows_affected() == 0 => return Err(stale()),
        Ok(_) => {}
        Err(e) if is_unique_violation(&e) => return Err(invalid("name", "a role with this name already exists")),
        Err(e) => return Err(e.into()),
    }
    if let Some(p) = &req.permissions {
        let grants = clean_grants(&ctx.principal, p)?;
        if grants != before.permissions {
            let old: HashMap<&str, &str> =
                before.permissions.iter().map(|g| (g.key.as_str(), g.scope.as_str())).collect();
            let new: HashMap<&str, &str> = grants.iter().map(|g| (g.key.as_str(), g.scope.as_str())).collect();
            let added: Vec<_> = grants.iter().filter(|g| old.get(g.key.as_str()) != Some(&g.scope.as_str())).collect();
            let removed: Vec<_> =
                before.permissions.iter().filter(|g| !new.contains_key(g.key.as_str())).map(|g| &g.key).collect();
            changes.insert("permissions".into(), json!({ "granted": added, "revoked": removed }));
            write_grants(&mut ctx, id, &grants).await?;
        }
    }
    if !changes.is_empty() {
        ctx.audit(&meta, "company.role.updated", "role", id, changes.into()).await?;
    }
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

/// Delete a custom role that nobody holds.
#[utoipa::path(delete, path = "/api/v1/roles/{id}", tag = "organisation", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    responses((status = 204), (status = 403), (status = 404), (status = 409)))]
pub async fn delete(mut ctx: CompanyCtx, meta: ClientMeta, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    ctx.principal.require(&COMPANY_ROLES_DELETE)?;
    let before = detail(&mut ctx, id).await?;
    if before.is_system {
        return Err(AppError::Conflict("system roles cannot be deleted".into()));
    }
    let keys: Vec<String> = before.permissions.iter().map(|g| g.key.clone()).collect();
    if !can_assign(&ctx.principal, &keys) {
        return Err(AppError::Forbidden("this role holds permissions you do not have".into()));
    }
    let held: i64 = sqlx::query_scalar("SELECT count(*) FROM membership_roles WHERE role_id = $1")
        .bind(id)
        .fetch_one(ctx.tx.conn())
        .await?;
    if held > 0 {
        return Err(AppError::Conflict(format!("{held} people still hold this role; reassign them first")));
    }
    sqlx::query("UPDATE company_invitations SET role_id = NULL WHERE role_id = $1 AND status = 'pending'")
        .bind(id)
        .execute(ctx.tx.conn())
        .await?;
    sqlx::query("DELETE FROM roles WHERE id = $1").bind(id).execute(ctx.tx.conn()).await?;
    ctx.audit(&meta, "company.role.deleted", "role", id, json!({ "name": before.name })).await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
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

    #[test]
    fn cannot_grant_broader_scope_than_held() {
        let mut p = who(&["company.members.view"]);
        p.grants[0].scope = Scope::Team;
        let perm = &catalog::COMPANY_MEMBERS_VIEW;
        assert!(can_grant(&p, perm, Scope::Own));
        assert!(can_grant(&p, perm, Scope::Team));
        assert!(!can_grant(&p, perm, Scope::Company));
        // A branch-limited grant cannot be handed out unrestricted.
        p.grants[0].scope = Scope::Company;
        p.grants[0].branch_id = Some(Uuid::now_v7());
        assert!(!can_grant(&p, perm, Scope::Own));
        assert!(!can_grant(&p, &catalog::COMPANY_ROLES_EDIT, Scope::Own));
    }
}
