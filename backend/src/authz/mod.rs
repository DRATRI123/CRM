//! Authorization: RBAC grants with ABAC-style record scopes.
//!
//! The flow for every protected operation is:
//!
//! 1. `load_principal` builds a [`Principal`] for (user, active company) from
//!    the database — inside a tenant-scoped transaction, so RLS applies.
//! 2. `principal.decide(permission)` returns an [`AccessDecision`]: either
//!    `Denied`, or the list of [`Coverage`]s that grant it.
//! 3. Single-record operations call [`AccessDecision::permits`]; list
//!    endpoints translate the coverages into SQL predicates so only
//!    authorised rows are ever fetched.
//!
//! Frontend checks are cosmetic. This module is the authority.

pub mod catalog;

use serde::Serialize;
use sqlx::PgConnection;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::error::AppError;
pub use catalog::{Action, Permission};

/// Breadth of records a grant reaches, from narrowest to broadest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    /// Records the user owns.
    Own,
    /// Records owned by the user or anyone in their reporting line below them.
    Team,
    /// Records in the user's department.
    Department,
    /// Records in the user's branch.
    Branch,
    /// Every record in the company.
    Company,
}

impl Scope {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "own" => Scope::Own,
            "team" => Scope::Team,
            "department" => Scope::Department,
            "branch" => Scope::Branch,
            "company" => Scope::Company,
            _ => return None,
        })
    }
}

/// One permission grant as held by a principal (role grant + where the role applies).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    pub permission_key: String,
    pub scope: Scope,
    /// The role assignment is limited to this branch.
    pub branch_id: Option<Uuid>,
    /// The role assignment is limited to this department.
    pub department_id: Option<Uuid>,
}

/// A grant that applies to the requested permission.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Coverage {
    pub scope: Scope,
    pub branch_id: Option<Uuid>,
    pub department_id: Option<Uuid>,
}

/// The attributes of a record that authorization decisions depend on.
#[derive(Debug, Clone, Default)]
pub struct RecordAttrs {
    pub owner_user_id: Option<Uuid>,
    pub branch_id: Option<Uuid>,
    pub department_id: Option<Uuid>,
}

/// The authenticated actor inside one company.
#[derive(Debug, Clone)]
pub struct Principal {
    pub user_id: Uuid,
    pub company_id: Uuid,
    pub membership_id: Uuid,
    pub is_owner: bool,
    pub branch_id: Option<Uuid>,
    pub department_id: Option<Uuid>,
    /// Users reporting (directly or indirectly) to this principal.
    pub team_user_ids: Vec<Uuid>,
    pub grants: Vec<Grant>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccessDecision {
    Denied,
    Allowed(Vec<Coverage>),
}

impl Principal {
    pub fn decide(&self, permission: &Permission) -> AccessDecision {
        if self.is_owner {
            return AccessDecision::Allowed(vec![Coverage {
                scope: Scope::Company,
                branch_id: None,
                department_id: None,
            }]);
        }
        let mut coverages: Vec<Coverage> = self
            .grants
            .iter()
            .filter(|g| g.permission_key == permission.key)
            .map(|g| Coverage { scope: g.scope, branch_id: g.branch_id, department_id: g.department_id })
            .collect();
        if coverages.is_empty() {
            return AccessDecision::Denied;
        }
        // An unrestricted company-wide coverage subsumes every other one.
        if let Some(full) = coverages
            .iter()
            .find(|c| c.scope == Scope::Company && c.branch_id.is_none() && c.department_id.is_none())
            .cloned()
        {
            return AccessDecision::Allowed(vec![full]);
        }
        coverages.sort_by_key(|c| std::cmp::Reverse(c.scope));
        coverages.dedup();
        AccessDecision::Allowed(coverages)
    }

    /// Fail with `403 forbidden` unless the permission is granted at all.
    pub fn require(&self, permission: &Permission) -> Result<Vec<Coverage>, AppError> {
        match self.decide(permission) {
            AccessDecision::Allowed(c) => Ok(c),
            AccessDecision::Denied => Err(AppError::Forbidden(format!("missing permission `{}`", permission.key))),
        }
    }

    /// Fail with `403 forbidden` unless the permission covers this specific record.
    pub fn require_for(&self, permission: &Permission, record: &RecordAttrs) -> Result<(), AppError> {
        if self.decide(permission).permits(self, record) {
            Ok(())
        } else {
            Err(AppError::Forbidden(format!("`{}` does not cover this record", permission.key)))
        }
    }
}

impl AccessDecision {
    pub fn is_allowed(&self) -> bool {
        matches!(self, AccessDecision::Allowed(_))
    }

    /// The decision as the JSON argument of the SQL function
    /// `app_scope_permits(filter, owner, branch, department)`, so list
    /// queries can return only rows this decision reaches. `Denied` becomes
    /// an empty array, which matches nothing.
    pub fn scope_filter(&self, who: &Principal) -> serde_json::Value {
        let AccessDecision::Allowed(coverages) = self else { return serde_json::Value::Array(vec![]) };
        let entries = coverages
            .iter()
            .map(|c| {
                let users: Vec<Uuid> = match c.scope {
                    Scope::Own => vec![who.user_id],
                    Scope::Team => std::iter::once(who.user_id).chain(who.team_user_ids.iter().copied()).collect(),
                    _ => vec![],
                };
                serde_json::json!({
                    "scope": c.scope,
                    "restrict_branch": c.branch_id,
                    "restrict_department": c.department_id,
                    "home_branch": c.branch_id.or(who.branch_id),
                    "home_department": c.department_id.or(who.department_id),
                    "users": users,
                })
            })
            .collect();
        serde_json::Value::Array(entries)
    }

    /// Does any coverage reach this record?
    pub fn permits(&self, who: &Principal, record: &RecordAttrs) -> bool {
        let AccessDecision::Allowed(coverages) = self else { return false };
        coverages.iter().any(|c| coverage_permits(c, who, record))
    }
}

fn coverage_permits(c: &Coverage, who: &Principal, r: &RecordAttrs) -> bool {
    // Role-assignment restrictions first.
    if c.branch_id.is_some() && r.branch_id != c.branch_id {
        return false;
    }
    if c.department_id.is_some() && r.department_id != c.department_id {
        return false;
    }
    let owned_by = |u: Uuid| r.owner_user_id == Some(u);
    match c.scope {
        Scope::Company => true,
        Scope::Branch => {
            let home = c.branch_id.or(who.branch_id);
            home.is_some() && r.branch_id == home
        }
        Scope::Department => {
            let home = c.department_id.or(who.department_id);
            home.is_some() && r.department_id == home
        }
        Scope::Team => owned_by(who.user_id) || who.team_user_ids.iter().any(|u| owned_by(*u)),
        Scope::Own => owned_by(who.user_id),
    }
}

/// Load the principal for `user_id` in `company_id`.
///
/// `conn` must belong to a [`crate::db::TenantTx`] scoped to the same user
/// and company — RLS guarantees nothing from another company is readable.
/// Returns `403` if the user has no active membership.
pub async fn load_principal(conn: &mut PgConnection, user_id: Uuid, company_id: Uuid) -> Result<Principal, AppError> {
    #[derive(sqlx::FromRow)]
    struct MembershipRow {
        id: Uuid,
        is_owner: bool,
        branch_id: Option<Uuid>,
        department_id: Option<Uuid>,
    }

    let m: MembershipRow = sqlx::query_as(
        "SELECT m.id, m.is_owner, m.branch_id, m.department_id
           FROM company_memberships m
           JOIN companies c ON c.id = m.company_id
          WHERE m.user_id = $1 AND m.company_id = $2
            AND m.status = 'active' AND c.status = 'active' AND c.deleted_at IS NULL",
    )
    .bind(user_id)
    .bind(company_id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or_else(|| AppError::Forbidden("no active membership in this company".into()))?;

    let rows: Vec<(String, String, Option<Uuid>, Option<Uuid>)> = sqlx::query_as(
        "SELECT rp.permission_key, rp.scope, mr.branch_id, mr.department_id
           FROM membership_roles mr
           JOIN role_permissions rp ON rp.role_id = mr.role_id AND rp.company_id = mr.company_id
          WHERE mr.membership_id = $1 AND mr.company_id = $2",
    )
    .bind(m.id)
    .bind(company_id)
    .fetch_all(&mut *conn)
    .await?;

    let grants = rows
        .into_iter()
        .filter_map(|(key, scope, branch_id, department_id)| {
            Some(Grant { permission_key: key, scope: Scope::parse(&scope)?, branch_id, department_id })
        })
        .collect();

    let team_user_ids: Vec<Uuid> = sqlx::query_scalar(
        "WITH RECURSIVE team AS (
             SELECT id, user_id FROM company_memberships
              WHERE company_id = $1 AND reports_to_id = $2 AND status = 'active'
             UNION
             SELECT cm.id, cm.user_id FROM company_memberships cm
               JOIN team t ON cm.reports_to_id = t.id
              WHERE cm.company_id = $1 AND cm.status = 'active'
         )
         SELECT user_id FROM team",
    )
    .bind(company_id)
    .bind(m.id)
    .fetch_all(&mut *conn)
    .await?;

    Ok(Principal {
        user_id,
        company_id,
        membership_id: m.id,
        is_owner: m.is_owner,
        branch_id: m.branch_id,
        department_id: m.department_id,
        team_user_ids,
        grants,
    })
}

#[cfg(test)]
mod tests {
    use super::catalog::*;
    use super::*;

    fn id() -> Uuid {
        Uuid::now_v7()
    }

    fn principal(grants: Vec<Grant>) -> Principal {
        Principal {
            user_id: id(),
            company_id: id(),
            membership_id: id(),
            is_owner: false,
            branch_id: Some(id()),
            department_id: Some(id()),
            team_user_ids: vec![id()],
            grants,
        }
    }

    fn grant(p: &Permission, scope: Scope) -> Grant {
        Grant { permission_key: p.key.into(), scope, branch_id: None, department_id: None }
    }

    #[test]
    fn no_grant_means_denied() {
        let p = principal(vec![grant(&COMPANY_BRANCHES_VIEW, Scope::Company)]);
        assert_eq!(p.decide(&COMPANY_BRANCHES_DELETE), AccessDecision::Denied);
        assert!(p.require(&COMPANY_BRANCHES_DELETE).is_err());
    }

    #[test]
    fn owner_has_everything() {
        let mut p = principal(vec![]);
        p.is_owner = true;
        for perm in ALL {
            assert!(p.decide(perm).permits(&p, &RecordAttrs::default()));
        }
    }

    #[test]
    fn company_scope_subsumes_narrower_grants() {
        let p = principal(vec![grant(&COMPANY_MEMBERS_VIEW, Scope::Own), grant(&COMPANY_MEMBERS_VIEW, Scope::Company)]);
        match p.decide(&COMPANY_MEMBERS_VIEW) {
            AccessDecision::Allowed(c) => assert_eq!(c.len(), 1),
            AccessDecision::Denied => panic!("should be allowed"),
        }
    }

    #[test]
    fn own_scope_only_reaches_owned_records() {
        let p = principal(vec![grant(&COMPANY_MEMBERS_EDIT, Scope::Own)]);
        let mine = RecordAttrs { owner_user_id: Some(p.user_id), ..Default::default() };
        let theirs = RecordAttrs { owner_user_id: Some(id()), ..Default::default() };
        assert!(p.require_for(&COMPANY_MEMBERS_EDIT, &mine).is_ok());
        assert!(p.require_for(&COMPANY_MEMBERS_EDIT, &theirs).is_err());
    }

    #[test]
    fn team_scope_reaches_reports() {
        let p = principal(vec![grant(&COMPANY_MEMBERS_EDIT, Scope::Team)]);
        let report = RecordAttrs { owner_user_id: Some(p.team_user_ids[0]), ..Default::default() };
        let stranger = RecordAttrs { owner_user_id: Some(id()), ..Default::default() };
        let d = p.decide(&COMPANY_MEMBERS_EDIT);
        assert!(d.permits(&p, &report));
        assert!(!d.permits(&p, &stranger));
    }

    #[test]
    fn branch_scope_uses_home_branch() {
        let p = principal(vec![grant(&COMPANY_BRANCHES_EDIT, Scope::Branch)]);
        let here = RecordAttrs { branch_id: p.branch_id, ..Default::default() };
        let elsewhere = RecordAttrs { branch_id: Some(id()), ..Default::default() };
        let d = p.decide(&COMPANY_BRANCHES_EDIT);
        assert!(d.permits(&p, &here));
        assert!(!d.permits(&p, &elsewhere));
    }

    #[test]
    fn role_assignment_restricted_to_branch() {
        let other_branch = id();
        let p = principal(vec![Grant {
            permission_key: COMPANY_DEPARTMENTS_VIEW.key.into(),
            scope: Scope::Company,
            branch_id: Some(other_branch),
            department_id: None,
        }]);
        let d = p.decide(&COMPANY_DEPARTMENTS_VIEW);
        assert!(d.permits(&p, &RecordAttrs { branch_id: Some(other_branch), ..Default::default() }));
        assert!(!d.permits(&p, &RecordAttrs { branch_id: p.branch_id, ..Default::default() }));
    }

    #[test]
    fn department_scope_without_home_department_denies() {
        let mut p = principal(vec![grant(&COMPANY_MEMBERS_VIEW, Scope::Department)]);
        p.department_id = None;
        let r = RecordAttrs { department_id: None, ..Default::default() };
        assert!(!p.decide(&COMPANY_MEMBERS_VIEW).permits(&p, &r));
    }

    #[test]
    fn scope_parse_round_trip() {
        for s in ["own", "team", "department", "branch", "company"] {
            assert!(Scope::parse(s).is_some());
        }
        assert!(Scope::parse("galaxy").is_none());
        assert!(Scope::Company > Scope::Own);
    }
}
