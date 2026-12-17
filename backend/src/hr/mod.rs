//! Human resources: employee profiles, encrypted compensation, shifts,
//! holidays, attendance and leave.
//!
//! Everyone may read and act on their own HR records (self-service: own
//! profile, own salary, check in/out, request leave). Acting on someone
//! else's record needs the matching `hr.*` permission with a scope that
//! covers that person, evaluated by [`Subject::permits`].

pub mod attendance;
pub mod compensation;
pub mod holidays;
pub mod leave;
pub mod profiles;
pub mod shifts;

use chrono::{NaiveDate, NaiveDateTime, NaiveTime};
use uuid::Uuid;

use crate::{
    authz::{Permission, RecordAttrs},
    company::CompanyCtx,
    error::{AppError, AppResult},
};

/// The person an HR request is about.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Subject {
    pub membership_id: Uuid,
    pub user_id: Uuid,
    pub full_name: String,
    pub branch_id: Option<Uuid>,
    pub department_id: Option<Uuid>,
    pub status: String,
}

impl Subject {
    pub fn attrs(&self) -> RecordAttrs {
        RecordAttrs { owner_user_id: Some(self.user_id), branch_id: self.branch_id, department_id: self.department_id }
    }

    pub fn is_self(&self, ctx: &CompanyCtx) -> bool {
        self.membership_id == ctx.principal.membership_id
    }

    /// Does `permission` cover this person for the caller?
    pub fn permits(&self, ctx: &CompanyCtx, permission: &Permission) -> bool {
        ctx.principal.decide(permission).permits(&ctx.principal, &self.attrs())
    }

    /// Self, or `permission` covers this person.
    pub fn self_or(&self, ctx: &CompanyCtx, permission: &Permission) -> bool {
        self.is_self(ctx) || self.permits(ctx, permission)
    }

    /// `permission` covers this person, and (unless the caller is an owner)
    /// it is not the caller themself — nobody sets their own salary or
    /// approves their own leave.
    pub fn others_only(&self, ctx: &CompanyCtx, permission: &Permission) -> AppResult<()> {
        if self.is_self(ctx) && !ctx.principal.is_owner {
            return Err(AppError::Forbidden("you cannot do this for yourself".into()));
        }
        if !self.permits(ctx, permission) {
            return Err(AppError::Forbidden(format!("`{}` does not cover this person", permission.key)));
        }
        Ok(())
    }
}

/// Load a member of the active company by membership id.
pub async fn subject(ctx: &mut CompanyCtx, membership_id: Uuid) -> AppResult<Subject> {
    sqlx::query_as(
        "SELECT m.id AS membership_id, m.user_id, u.full_name, m.branch_id, m.department_id, m.status
           FROM company_memberships m JOIN users u ON u.id = m.user_id
          WHERE m.id = $1",
    )
    .bind(membership_id)
    .fetch_optional(ctx.tx.conn())
    .await?
    .ok_or(AppError::NotFound)
}

/// The company's current local date and time.
pub async fn local_now(ctx: &mut CompanyCtx) -> AppResult<NaiveDateTime> {
    Ok(sqlx::query_scalar("SELECT app_local_now(timezone) FROM companies WHERE id = $1")
        .bind(ctx.company_id())
        .fetch_one(ctx.tx.conn())
        .await?)
}

/// The shift that applies to a member: their own, else the company default.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ShiftRule {
    pub id: Uuid,
    pub name: String,
    pub start_time: NaiveTime,
    pub end_time: NaiveTime,
    pub grace_minutes: i32,
    pub weekly_off: Vec<i16>,
}

pub async fn shift_for(ctx: &mut CompanyCtx, membership_id: Uuid) -> AppResult<Option<ShiftRule>> {
    Ok(sqlx::query_as(
        "SELECT s.id, s.name, s.start_time, s.end_time, s.grace_minutes, s.weekly_off
           FROM shifts s
          WHERE s.id = coalesce((SELECT shift_id FROM employee_profiles WHERE membership_id = $1),
                                (SELECT id FROM shifts WHERE is_default))",
    )
    .bind(membership_id)
    .fetch_optional(ctx.tx.conn())
    .await?)
}

/// Days off of a member (Sunday when no shift is configured).
pub fn weekly_off(shift: Option<&ShiftRule>) -> Vec<i16> {
    shift.map(|s| s.weekly_off.clone()).unwrap_or_else(|| vec![0])
}

/// Holidays (non-optional) that apply to a member's branch in a date range.
pub async fn holidays_between(
    ctx: &mut CompanyCtx,
    branch_id: Option<Uuid>,
    from: NaiveDate,
    to: NaiveDate,
) -> AppResult<Vec<NaiveDate>> {
    Ok(sqlx::query_scalar(
        "SELECT on_date FROM holidays
          WHERE on_date BETWEEN $1 AND $2 AND NOT is_optional
            AND (branch_id IS NULL OR branch_id = $3)",
    )
    .bind(from)
    .bind(to)
    .bind(branch_id)
    .fetch_all(ctx.tx.conn())
    .await?)
}

pub fn is_unique_violation(e: &sqlx::Error) -> bool {
    e.as_database_error().is_some_and(|d| d.code().as_deref() == Some("23505"))
}

/// Parse `HH:MM` (or `HH:MM:SS`).
pub fn parse_time(field: &str, s: &str) -> AppResult<NaiveTime> {
    NaiveTime::parse_from_str(s.trim(), "%H:%M")
        .or_else(|_| NaiveTime::parse_from_str(s.trim(), "%H:%M:%S"))
        .map_err(|_| crate::auth::invalid(field, "must be a time like 09:30"))
}

/// Serialise times as `HH:MM`.
pub mod hhmm {
    use chrono::NaiveTime;
    use serde::Serializer;

    pub fn serialize<S: Serializer>(t: &NaiveTime, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&t.format("%H:%M").to_string())
    }
}
