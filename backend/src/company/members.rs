//! People in the active company: list, edit, suspend, remove, ownership
//! and role assignments.

use std::collections::HashSet;

use axum::{
    Json,
    extract::{Path, Query},
    http::StatusCode,
};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::{CompanyCtx, clean_optional, diff, nullable, roles, stale};
use crate::{
    auth::invalid,
    authz::{
        RecordAttrs,
        catalog::{COMPANY_MEMBERS_ASSIGN, COMPANY_MEMBERS_DELETE, COMPANY_MEMBERS_EDIT, COMPANY_MEMBERS_VIEW},
    },
    error::{AppError, AppResult},
    http::client::ClientMeta,
};

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, PartialEq, Eq)]
pub struct RoleAssignment {
    pub role_id: Uuid,
    #[serde(default)]
    pub role_name: Option<String>,
    /// Limit the role to this branch.
    #[serde(default)]
    pub branch_id: Option<Uuid>,
    /// Limit the role to this department.
    #[serde(default)]
    pub department_id: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize, ToSchema, sqlx::FromRow)]
pub struct Member {
    /// Membership id.
    pub id: Uuid,
    pub user_id: Uuid,
    pub full_name: String,
    pub display_name: Option<String>,
    pub email: String,
    pub avatar_url: Option<String>,
    /// `active`, `suspended` or `left`.
    pub status: String,
    pub is_owner: bool,
    pub job_title: Option<String>,
    pub employee_code: Option<String>,
    pub branch_id: Option<Uuid>,
    pub branch_name: Option<String>,
    pub department_id: Option<Uuid>,
    pub department_name: Option<String>,
    /// Membership id of the manager.
    pub reports_to_id: Option<Uuid>,
    pub reports_to_name: Option<String>,
    pub joined_on: Option<NaiveDate>,
    #[schema(value_type = Vec<RoleAssignment>)]
    pub roles: sqlx::types::Json<Vec<RoleAssignment>>,
    pub version: i32,
}

const SELECT: &str = "SELECT m.id, m.user_id, u.full_name, u.display_name, u.email, u.avatar_url, m.status, m.is_owner,
        m.job_title, m.employee_code, m.branch_id, b.name AS branch_name, m.department_id, d.name AS department_name,
        m.reports_to_id, mu.full_name AS reports_to_name, m.joined_on, m.version,
        coalesce((SELECT jsonb_agg(jsonb_build_object('role_id', r.id, 'role_name', r.name,
                                                      'branch_id', mr.branch_id, 'department_id', mr.department_id)
                                   ORDER BY r.name)
                    FROM membership_roles mr JOIN roles r ON r.id = mr.role_id
                   WHERE mr.membership_id = m.id), '[]'::jsonb) AS roles
   FROM company_memberships m
   JOIN users u ON u.id = m.user_id
   LEFT JOIN branches b ON b.id = m.branch_id
   LEFT JOIN departments d ON d.id = m.department_id
   LEFT JOIN company_memberships rm ON rm.id = m.reports_to_id
   LEFT JOIN users mu ON mu.id = rm.user_id";

fn attrs(m: &Member) -> RecordAttrs {
    RecordAttrs { owner_user_id: Some(m.user_id), branch_id: m.branch_id, department_id: m.department_id }
}

async fn load(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<Member> {
    sqlx::query_as(&format!("{SELECT} WHERE m.id = $1"))
        .bind(id)
        .fetch_optional(ctx.tx.conn())
        .await?
        .ok_or(AppError::NotFound)
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct MemberQuery {
    /// `active`, `suspended`, `left`, or `current` (active + suspended, the default).
    pub status: Option<String>,
    /// Matches name, email, job title or employee code.
    pub q: Option<String>,
}

/// Members the caller may see.
#[utoipa::path(get, path = "/api/v1/members", tag = "organisation", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), MemberQuery),
    responses((status = 200, body = Vec<Member>), (status = 403)))]
pub async fn list(mut ctx: CompanyCtx, Query(q): Query<MemberQuery>) -> AppResult<Json<Vec<Member>>> {
    ctx.principal.require(&COMPANY_MEMBERS_VIEW)?;
    let filter = ctx.principal.decide(&COMPANY_MEMBERS_VIEW).scope_filter(&ctx.principal);
    let statuses: Vec<&str> = match q.status.as_deref().unwrap_or("current") {
        "current" => vec!["active", "suspended"],
        s @ ("active" | "suspended" | "left") => vec![s],
        _ => return Err(invalid("status", "must be current, active, suspended or left")),
    };
    let search = q.q.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(|s| {
        let escaped = s.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
        format!("%{escaped}%")
    });
    let rows = sqlx::query_as(&format!(
        "{SELECT}
          WHERE app_scope_permits($1, m.user_id, m.branch_id, m.department_id)
            AND m.status = ANY($2)
            AND ($3::text IS NULL OR u.full_name ILIKE $3 OR u.email ILIKE $3
                 OR m.job_title ILIKE $3 OR m.employee_code ILIKE $3)
          ORDER BY m.is_owner DESC, u.full_name"
    ))
    .bind(filter)
    .bind(&statuses)
    .bind(search)
    .fetch_all(ctx.tx.conn())
    .await?;
    ctx.commit().await?;
    Ok(Json(rows))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateMember {
    pub version: i32,
    /// `""` clears it.
    pub job_title: Option<String>,
    /// `""` clears it.
    pub employee_code: Option<String>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<Uuid>, nullable)]
    pub branch_id: Option<Option<Uuid>>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<Uuid>, nullable)]
    pub department_id: Option<Option<Uuid>>,
    /// Membership id of the manager; `null` clears it.
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<Uuid>, nullable)]
    pub reports_to_id: Option<Option<Uuid>>,
    /// `active` or `suspended`.
    pub status: Option<String>,
    /// Owners only. Every company keeps at least one owner.
    pub is_owner: Option<bool>,
}

async fn other_active_owner_exists(ctx: &mut CompanyCtx, except: Uuid) -> AppResult<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM company_memberships
                  WHERE company_id = app_current_company() AND is_owner AND status = 'active' AND id <> $1)",
    )
    .bind(except)
    .fetch_one(ctx.tx.conn())
    .await?)
}

fn owner_only(ctx: &CompanyCtx, target: &Member) -> AppResult<()> {
    if target.is_owner && !ctx.principal.is_owner {
        return Err(AppError::Forbidden("only an owner can change another owner".into()));
    }
    Ok(())
}

/// Edit a membership: title, code, placement, manager, status, ownership.
#[utoipa::path(patch, path = "/api/v1/members/{id}", tag = "organisation", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    request_body = UpdateMember,
    responses((status = 200, body = Member), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn update(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<UpdateMember>,
) -> AppResult<Json<Member>> {
    ctx.principal.require(&COMPANY_MEMBERS_EDIT)?;
    let cur = load(&mut ctx, id).await?;
    ctx.principal.require_for(&COMPANY_MEMBERS_EDIT, &attrs(&cur))?;
    owner_only(&ctx, &cur)?;
    if cur.status == "left" {
        return Err(AppError::Conflict("this person has left the company; invite them again instead".into()));
    }
    if req.version != cur.version {
        return Err(stale());
    }
    let is_self = cur.user_id == ctx.user.user_id;

    let job_title = match &req.job_title {
        Some(v) => clean_optional("job_title", v, 120)?,
        None => cur.job_title.clone(),
    };
    let employee_code = match &req.employee_code {
        Some(v) => clean_optional("employee_code", v, 40)?,
        None => cur.employee_code.clone(),
    };
    let branch_id = req.branch_id.unwrap_or(cur.branch_id);
    let department_id = req.department_id.unwrap_or(cur.department_id);
    let reports_to_id = req.reports_to_id.unwrap_or(cur.reports_to_id);
    let status = req.status.clone().unwrap_or_else(|| cur.status.clone());
    let is_owner = req.is_owner.unwrap_or(cur.is_owner);

    if branch_id != cur.branch_id || department_id != cur.department_id {
        // The edit must also be allowed where the person lands.
        ctx.principal.require_for(
            &COMPANY_MEMBERS_EDIT,
            &RecordAttrs { owner_user_id: Some(cur.user_id), branch_id, department_id },
        )?;
        let (branch_ok, dept_ok): (bool, bool) = sqlx::query_as(
            "SELECT $1::uuid IS NULL OR EXISTS (SELECT 1 FROM branches WHERE id = $1 AND deleted_at IS NULL),
                    $2::uuid IS NULL OR EXISTS (SELECT 1 FROM departments WHERE id = $2 AND deleted_at IS NULL)",
        )
        .bind(branch_id)
        .bind(department_id)
        .fetch_one(ctx.tx.conn())
        .await?;
        if !branch_ok {
            return Err(invalid("branch_id", "is not a branch of this company"));
        }
        if !dept_ok {
            return Err(invalid("department_id", "is not a department of this company"));
        }
    }
    if reports_to_id != cur.reports_to_id
        && let Some(manager) = reports_to_id
    {
        if manager == id {
            return Err(invalid("reports_to_id", "cannot be the person themselves"));
        }
        let (exists, cycle): (bool, bool) = sqlx::query_as(
            "WITH RECURSIVE below AS (
                 SELECT id FROM company_memberships WHERE reports_to_id = $1
                 UNION SELECT m.id FROM company_memberships m JOIN below ON m.reports_to_id = below.id
             )
             SELECT EXISTS (SELECT 1 FROM company_memberships WHERE id = $2 AND status = 'active'),
                    EXISTS (SELECT 1 FROM below WHERE id = $2)",
        )
        .bind(id)
        .bind(manager)
        .fetch_one(ctx.tx.conn())
        .await?;
        if !exists {
            return Err(invalid("reports_to_id", "is not an active member of this company"));
        }
        if cycle {
            return Err(invalid("reports_to_id", "already reports to this person"));
        }
    }
    if status != cur.status {
        if status != "active" && status != "suspended" {
            return Err(invalid("status", "must be active or suspended"));
        }
        if is_self {
            return Err(invalid("status", "you cannot suspend yourself"));
        }
        if status == "suspended" && cur.is_owner && !other_active_owner_exists(&mut ctx, id).await? {
            return Err(AppError::Conflict("the company must keep at least one active owner".into()));
        }
    }
    if is_owner != cur.is_owner {
        if !ctx.principal.is_owner {
            return Err(AppError::Forbidden("only an owner can grant or remove ownership".into()));
        }
        if is_owner && status != "active" {
            return Err(invalid("is_owner", "only active members can become owners"));
        }
        if !is_owner && !other_active_owner_exists(&mut ctx, id).await? {
            return Err(AppError::Conflict("the company must keep at least one active owner".into()));
        }
    }

    let done = sqlx::query(
        "UPDATE company_memberships
            SET job_title = $2, employee_code = $3, branch_id = $4, department_id = $5, reports_to_id = $6,
                status = $7, is_owner = $8
          WHERE id = $1 AND version = $9",
    )
    .bind(id)
    .bind(&job_title)
    .bind(&employee_code)
    .bind(branch_id)
    .bind(department_id)
    .bind(reports_to_id)
    .bind(&status)
    .bind(is_owner)
    .bind(req.version)
    .execute(ctx.tx.conn())
    .await
    .map_err(|e| {
        if e.as_database_error().is_some_and(|d| d.code().as_deref() == Some("23505")) {
            invalid("employee_code", "is already used by someone else")
        } else {
            e.into()
        }
    })?;
    if done.rows_affected() == 0 {
        return Err(stale());
    }

    let mut changes = Map::new();
    diff(&mut changes, "job_title", json!(cur.job_title), json!(job_title));
    diff(&mut changes, "employee_code", json!(cur.employee_code), json!(employee_code));
    diff(&mut changes, "branch_id", json!(cur.branch_id), json!(branch_id));
    diff(&mut changes, "department_id", json!(cur.department_id), json!(department_id));
    diff(&mut changes, "reports_to_id", json!(cur.reports_to_id), json!(reports_to_id));
    diff(&mut changes, "status", json!(cur.status), json!(status));
    diff(&mut changes, "is_owner", json!(cur.is_owner), json!(is_owner));
    if !changes.is_empty() {
        let action = if is_owner != cur.is_owner {
            "company.member.ownership_changed"
        } else if status != cur.status {
            if status == "suspended" { "company.member.suspended" } else { "company.member.reactivated" }
        } else {
            "company.member.updated"
        };
        ctx.audit(&meta, action, "membership", id, Value::Object(changes)).await?;
    }
    let m = load(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(m))
}

/// Remove someone from the company. Their reports move up to their manager,
/// and their role assignments end. The person keeps their account.
#[utoipa::path(delete, path = "/api/v1/members/{id}", tag = "organisation", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    responses((status = 204), (status = 403), (status = 404), (status = 409)))]
pub async fn remove(mut ctx: CompanyCtx, meta: ClientMeta, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    ctx.principal.require(&COMPANY_MEMBERS_DELETE)?;
    let cur = load(&mut ctx, id).await?;
    ctx.principal.require_for(&COMPANY_MEMBERS_DELETE, &attrs(&cur))?;
    owner_only(&ctx, &cur)?;
    if cur.status == "left" {
        return Err(AppError::NotFound);
    }
    if cur.user_id == ctx.user.user_id {
        return Err(AppError::Conflict("you cannot remove yourself".into()));
    }
    if cur.is_owner && !other_active_owner_exists(&mut ctx, id).await? {
        return Err(AppError::Conflict("the company must keep at least one active owner".into()));
    }
    sqlx::query("UPDATE company_memberships SET reports_to_id = $2 WHERE reports_to_id = $1")
        .bind(id)
        .bind(cur.reports_to_id)
        .execute(ctx.tx.conn())
        .await?;
    sqlx::query("DELETE FROM membership_roles WHERE membership_id = $1").bind(id).execute(ctx.tx.conn()).await?;
    sqlx::query(
        "UPDATE company_memberships SET status = 'left', left_on = current_date, is_owner = false, reports_to_id = NULL
          WHERE id = $1",
    )
    .bind(id)
    .execute(ctx.tx.conn())
    .await?;
    ctx.audit(&meta, "company.member.removed", "membership", id, json!({ "user_id": cur.user_id, "email": cur.email }))
        .await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetRoles {
    /// The complete new set of role assignments.
    pub assignments: Vec<RoleAssignment>,
}

/// Replace a member's role assignments. You can only give or take away
/// roles whose permissions you hold yourself.
#[utoipa::path(put, path = "/api/v1/members/{id}/roles", tag = "organisation", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    request_body = SetRoles,
    responses((status = 200, body = Member), (status = 403), (status = 404), (status = 422)))]
pub async fn set_roles(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<SetRoles>,
) -> AppResult<Json<Member>> {
    ctx.principal.require(&COMPANY_MEMBERS_ASSIGN)?;
    let cur = load(&mut ctx, id).await?;
    ctx.principal.require_for(&COMPANY_MEMBERS_ASSIGN, &attrs(&cur))?;
    owner_only(&ctx, &cur)?;
    if cur.status == "left" {
        return Err(AppError::Conflict("this person has left the company".into()));
    }
    if cur.user_id == ctx.user.user_id && !ctx.principal.is_owner {
        return Err(AppError::Forbidden("you cannot change your own roles".into()));
    }
    if req.assignments.len() > 50 {
        return Err(invalid("assignments", "too many role assignments"));
    }

    let key = |a: &RoleAssignment| (a.role_id, a.branch_id, a.department_id);
    let old: HashSet<_> = cur.roles.0.iter().map(key).collect();
    let new: HashSet<_> = req.assignments.iter().map(key).collect();

    let assignable = roles::assignable(&mut ctx).await?;
    for (role, branch, dept) in old.symmetric_difference(&new) {
        if !assignable.contains(role) {
            return Err(AppError::Forbidden("you can only assign roles whose permissions you hold".into()));
        }
        let ok: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM roles WHERE id = $1)
                AND ($2::uuid IS NULL OR EXISTS (SELECT 1 FROM branches WHERE id = $2 AND deleted_at IS NULL))
                AND ($3::uuid IS NULL OR EXISTS (SELECT 1 FROM departments WHERE id = $3 AND deleted_at IS NULL))",
        )
        .bind(role)
        .bind(branch)
        .bind(dept)
        .fetch_one(ctx.tx.conn())
        .await?;
        if !ok {
            return Err(invalid("assignments", "refers to a role, branch or department that does not exist"));
        }
    }
    for (role, branch, dept) in old.difference(&new) {
        sqlx::query(
            "DELETE FROM membership_roles WHERE membership_id = $1 AND role_id = $2
                AND branch_id IS NOT DISTINCT FROM $3 AND department_id IS NOT DISTINCT FROM $4",
        )
        .bind(id)
        .bind(role)
        .bind(branch)
        .bind(dept)
        .execute(ctx.tx.conn())
        .await?;
    }
    let company_id = ctx.company_id();
    for (role, branch, dept) in new.difference(&old) {
        sqlx::query(
            "INSERT INTO membership_roles (company_id, membership_id, role_id, branch_id, department_id)
             VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(company_id)
        .bind(id)
        .bind(role)
        .bind(branch)
        .bind(dept)
        .execute(ctx.tx.conn())
        .await?;
    }
    if old != new {
        let strip = |v: &[RoleAssignment]| {
            v.iter()
                .map(|a| json!({ "role_id": a.role_id, "branch_id": a.branch_id, "department_id": a.department_id }))
                .collect::<Vec<_>>()
        };
        ctx.audit(
            &meta,
            "company.member.roles_changed",
            "membership",
            id,
            json!({ "roles": { "from": strip(&cur.roles.0), "to": strip(&req.assignments) } }),
        )
        .await?;
    }
    let m = load(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(m))
}
