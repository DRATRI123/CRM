//! Employee profiles: personal details, emergency contacts, employment type,
//! probation and shift. People edit their own personal details; HR (with
//! `hr.employees.edit` covering the person) edits everything.

use axum::{Json, extract::Path};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;
use uuid::Uuid;

use super::{Subject, subject};
use crate::{
    auth::invalid,
    authz::catalog::{HR_EMPLOYEES_EDIT, HR_EMPLOYEES_VIEW, HR_SALARY_EDIT, HR_SALARY_VIEW},
    company::{CompanyCtx, clean_address, clean_email, clean_optional, diff, nullable, stale},
    error::{AppError, AppResult},
    http::client::ClientMeta,
};

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, PartialEq, Eq)]
pub struct EmergencyContact {
    pub name: String,
    #[serde(default)]
    pub relationship: Option<String>,
    pub phone: String,
}

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct EmployeeProfile {
    pub membership_id: Uuid,
    pub user_id: Uuid,
    pub full_name: String,
    pub email: String,
    pub avatar_url: Option<String>,
    pub status: String,
    pub job_title: Option<String>,
    pub employee_code: Option<String>,
    pub branch_name: Option<String>,
    pub department_name: Option<String>,
    pub reports_to_name: Option<String>,
    pub joined_on: Option<NaiveDate>,
    pub date_of_birth: Option<NaiveDate>,
    /// `female`, `male`, `other` or `undisclosed`.
    pub gender: Option<String>,
    pub phone: Option<String>,
    pub personal_email: Option<String>,
    #[schema(value_type = Object)]
    pub address: Value,
    #[schema(value_type = Vec<EmergencyContact>)]
    pub emergency_contacts: sqlx::types::Json<Vec<EmergencyContact>>,
    /// `full_time`, `part_time`, `contract` or `intern`.
    pub employment_type: String,
    pub probation_ends_on: Option<NaiveDate>,
    pub shift_id: Option<Uuid>,
    /// The shift that applies (own or the company default).
    pub shift_name: Option<String>,
    /// 0 until the profile is first saved.
    pub version: i32,
    /// What the caller may do here.
    #[sqlx(skip)]
    pub can_edit_personal: bool,
    #[sqlx(skip)]
    pub can_edit_employment: bool,
    #[sqlx(skip)]
    pub can_view_salary: bool,
    #[sqlx(skip)]
    pub can_edit_salary: bool,
}

async fn load(ctx: &mut CompanyCtx, s: &Subject) -> AppResult<EmployeeProfile> {
    let mut p: EmployeeProfile = sqlx::query_as(
        "SELECT m.id AS membership_id, m.user_id, u.full_name, u.email, u.avatar_url, m.status, m.job_title,
                m.employee_code, b.name AS branch_name, d.name AS department_name, mu.full_name AS reports_to_name,
                m.joined_on, p.date_of_birth, p.gender, p.phone, p.personal_email,
                coalesce(p.address, '{}'::jsonb) AS address,
                coalesce(p.emergency_contacts, '[]'::jsonb) AS emergency_contacts,
                coalesce(p.employment_type, 'full_time') AS employment_type, p.probation_ends_on, p.shift_id,
                (SELECT name FROM shifts s WHERE s.id = coalesce(p.shift_id, (SELECT id FROM shifts WHERE is_default)))
                    AS shift_name,
                coalesce(p.version, 0) AS version
           FROM company_memberships m
           JOIN users u ON u.id = m.user_id
           LEFT JOIN employee_profiles p ON p.membership_id = m.id
           LEFT JOIN branches b ON b.id = m.branch_id
           LEFT JOIN departments d ON d.id = m.department_id
           LEFT JOIN company_memberships rm ON rm.id = m.reports_to_id
           LEFT JOIN users mu ON mu.id = rm.user_id
          WHERE m.id = $1",
    )
    .bind(s.membership_id)
    .fetch_one(ctx.tx.conn())
    .await?;
    let hr_edit = s.permits(ctx, &HR_EMPLOYEES_EDIT);
    p.can_edit_personal = s.is_self(ctx) || hr_edit;
    p.can_edit_employment = hr_edit;
    p.can_view_salary = s.self_or(ctx, &HR_SALARY_VIEW);
    p.can_edit_salary = (!s.is_self(ctx) || ctx.principal.is_owner) && s.permits(ctx, &HR_SALARY_EDIT);
    Ok(p)
}

/// An employee's profile: yourself, or anyone `hr.employees.view` covers.
#[utoipa::path(get, path = "/api/v1/employees/{id}", tag = "hr", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path, description = "Membership id")),
    responses((status = 200, body = EmployeeProfile), (status = 403), (status = 404)))]
pub async fn get(mut ctx: CompanyCtx, Path(id): Path<Uuid>) -> AppResult<Json<EmployeeProfile>> {
    let s = subject(&mut ctx, id).await?;
    if !s.self_or(&ctx, &HR_EMPLOYEES_VIEW) {
        return Err(AppError::Forbidden("`hr.employees.view` does not cover this person".into()));
    }
    let p = load(&mut ctx, &s).await?;
    ctx.commit().await?;
    Ok(Json(p))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateProfile {
    /// The profile's `version` (0 if never saved).
    pub version: i32,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<NaiveDate>)]
    pub date_of_birth: Option<Option<NaiveDate>>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<String>)]
    pub gender: Option<Option<String>>,
    pub phone: Option<String>,
    pub personal_email: Option<String>,
    #[schema(value_type = Option<Object>)]
    pub address: Option<Value>,
    pub emergency_contacts: Option<Vec<EmergencyContact>>,
    // Employment fields: HR only.
    pub employment_type: Option<String>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<NaiveDate>)]
    pub probation_ends_on: Option<Option<NaiveDate>>,
    /// `null` = follow the company's default shift.
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<Uuid>)]
    pub shift_id: Option<Option<Uuid>>,
}

fn clean_contacts(list: &[EmergencyContact]) -> AppResult<Vec<EmergencyContact>> {
    if list.len() > 5 {
        return Err(invalid("emergency_contacts", "at most 5 contacts"));
    }
    list.iter()
        .map(|c| {
            let name = clean_optional("emergency_contacts", &c.name, 100)?;
            let phone = clean_optional("emergency_contacts", &c.phone, 32)?;
            let (Some(name), Some(phone)) = (name, phone) else {
                return Err(invalid("emergency_contacts", "each contact needs a name and a phone number"));
            };
            let relationship = clean_optional("emergency_contacts", c.relationship.as_deref().unwrap_or(""), 50)?;
            Ok(EmergencyContact { name, relationship, phone })
        })
        .collect()
}

/// Update a profile. Personal fields: the person or HR; employment fields: HR.
#[utoipa::path(patch, path = "/api/v1/employees/{id}", tag = "hr", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path, description = "Membership id")),
    request_body = UpdateProfile,
    responses((status = 200, body = EmployeeProfile), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn update(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<UpdateProfile>,
) -> AppResult<Json<EmployeeProfile>> {
    let s = subject(&mut ctx, id).await?;
    let before = load(&mut ctx, &s).await?;
    if !before.can_edit_personal {
        return Err(AppError::Forbidden("`hr.employees.edit` does not cover this person".into()));
    }
    let employment = req.employment_type.is_some() || req.probation_ends_on.is_some() || req.shift_id.is_some();
    if employment && !before.can_edit_employment {
        return Err(AppError::Forbidden("employment details need `hr.employees.edit`".into()));
    }
    if before.version != req.version {
        return Err(stale());
    }

    let mut changes = serde_json::Map::new();
    let dob = match req.date_of_birth {
        Some(d) => {
            if let Some(d) = d {
                let today = super::local_now(&mut ctx).await?.date();
                if d >= today || d.signed_duration_since(today).num_days().abs() > 120 * 366 {
                    return Err(invalid("date_of_birth", "is not a plausible date of birth"));
                }
            }
            d
        }
        None => before.date_of_birth,
    };
    let gender = match req.gender {
        Some(Some(g)) if ["female", "male", "other", "undisclosed"].contains(&g.as_str()) => Some(g),
        Some(Some(_)) => return Err(invalid("gender", "must be female, male, other or undisclosed")),
        Some(None) => None,
        None => before.gender.clone(),
    };
    let phone = match &req.phone {
        Some(v) => clean_optional("phone", v, 32)?,
        None => before.phone.clone(),
    };
    let personal_email = match &req.personal_email {
        Some(v) => clean_email("personal_email", v)?,
        None => before.personal_email.clone(),
    };
    let address = match &req.address {
        Some(a) => clean_address(a)?,
        None => before.address.clone(),
    };
    let contacts = match &req.emergency_contacts {
        Some(c) => clean_contacts(c)?,
        None => before.emergency_contacts.0.clone(),
    };
    let employment_type = match &req.employment_type {
        Some(t) if ["full_time", "part_time", "contract", "intern"].contains(&t.as_str()) => t.clone(),
        Some(_) => return Err(invalid("employment_type", "must be full_time, part_time, contract or intern")),
        None => before.employment_type.clone(),
    };
    let probation = req.probation_ends_on.unwrap_or(before.probation_ends_on);
    let shift_id = match req.shift_id {
        Some(Some(sid)) => {
            let ok: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM shifts WHERE id = $1)")
                .bind(sid)
                .fetch_one(ctx.tx.conn())
                .await?;
            if !ok {
                return Err(invalid("shift_id", "no such shift"));
            }
            Some(sid)
        }
        Some(None) => None,
        None => before.shift_id,
    };

    diff(&mut changes, "date_of_birth", json!(before.date_of_birth), json!(dob));
    diff(&mut changes, "gender", json!(before.gender), json!(gender));
    diff(&mut changes, "phone", json!(before.phone), json!(phone));
    diff(&mut changes, "personal_email", json!(before.personal_email), json!(personal_email));
    diff(&mut changes, "address", before.address.clone(), address.clone());
    if contacts != before.emergency_contacts.0 {
        changes.insert("emergency_contacts".into(), json!({ "count": contacts.len() }));
    }
    diff(&mut changes, "employment_type", json!(before.employment_type), json!(employment_type));
    diff(&mut changes, "probation_ends_on", json!(before.probation_ends_on), json!(probation));
    diff(&mut changes, "shift_id", json!(before.shift_id), json!(shift_id));

    let n = sqlx::query(
        "INSERT INTO employee_profiles AS p (membership_id, company_id, date_of_birth, gender, phone, personal_email,
                address, emergency_contacts, employment_type, probation_ends_on, shift_id)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
         ON CONFLICT (membership_id) DO UPDATE SET
                date_of_birth = EXCLUDED.date_of_birth, gender = EXCLUDED.gender, phone = EXCLUDED.phone,
                personal_email = EXCLUDED.personal_email, address = EXCLUDED.address,
                emergency_contacts = EXCLUDED.emergency_contacts, employment_type = EXCLUDED.employment_type,
                probation_ends_on = EXCLUDED.probation_ends_on, shift_id = EXCLUDED.shift_id
          WHERE p.version = $12",
    )
    .bind(id)
    .bind(ctx.company_id())
    .bind(dob)
    .bind(&gender)
    .bind(&phone)
    .bind(&personal_email)
    .bind(&address)
    .bind(sqlx::types::Json(&contacts))
    .bind(&employment_type)
    .bind(probation)
    .bind(shift_id)
    .bind(req.version)
    .execute(ctx.tx.conn())
    .await?;
    if n.rows_affected() == 0 {
        return Err(stale());
    }
    if !changes.is_empty() {
        ctx.audit(&meta, "hr.employee.updated", "membership", id, changes.into()).await?;
    }
    let p = load(&mut ctx, &s).await?;
    ctx.commit().await?;
    Ok(Json(p))
}
