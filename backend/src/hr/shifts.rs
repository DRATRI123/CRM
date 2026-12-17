//! Work shifts: hours, grace period for lateness and weekly days off.

use axum::{Json, extract::Path, http::StatusCode};
use chrono::NaiveTime;
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{hhmm, is_unique_violation, parse_time};
use crate::{
    auth::invalid,
    authz::catalog::HR_SHIFTS_MANAGE,
    company::{CompanyCtx, clean_required, diff, stale},
    error::{AppError, AppResult},
    http::client::ClientMeta,
};

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct Shift {
    pub id: Uuid,
    pub name: String,
    /// `HH:MM`, company local time.
    #[serde(with = "hhmm")]
    #[schema(value_type = String)]
    pub start_time: NaiveTime,
    #[serde(with = "hhmm")]
    #[schema(value_type = String)]
    pub end_time: NaiveTime,
    pub grace_minutes: i32,
    /// Days off: 0 = Sunday … 6 = Saturday.
    pub weekly_off: Vec<i16>,
    pub is_default: bool,
    /// People assigned explicitly (others follow the default shift).
    pub member_count: i64,
    pub version: i32,
}

const SELECT: &str =
    "SELECT s.id, s.name, s.start_time, s.end_time, s.grace_minutes, s.weekly_off, s.is_default, s.version,
        (SELECT count(*) FROM employee_profiles p JOIN company_memberships m ON m.id = p.membership_id
          WHERE p.shift_id = s.id AND m.status <> 'left') AS member_count
   FROM shifts s";

async fn load(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<Shift> {
    sqlx::query_as(&format!("{SELECT} WHERE s.id = $1"))
        .bind(id)
        .fetch_optional(ctx.tx.conn())
        .await?
        .ok_or(AppError::NotFound)
}

fn clean_days(days: &[i16]) -> AppResult<Vec<i16>> {
    let mut d: Vec<i16> = days.to_vec();
    d.sort_unstable();
    d.dedup();
    if d.iter().any(|x| !(0..=6).contains(x)) {
        return Err(invalid("weekly_off", "days are 0 (Sunday) to 6 (Saturday)"));
    }
    if d.len() == 7 {
        return Err(invalid("weekly_off", "a shift needs at least one working day"));
    }
    Ok(d)
}

fn check_grace(g: i32) -> AppResult<i32> {
    if (0..=240).contains(&g) { Ok(g) } else { Err(invalid("grace_minutes", "must be between 0 and 240")) }
}

/// Every shift in the company (visible to all members).
#[utoipa::path(get, path = "/api/v1/shifts", tag = "hr", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 200, body = Vec<Shift>)))]
pub async fn list(mut ctx: CompanyCtx) -> AppResult<Json<Vec<Shift>>> {
    let rows = sqlx::query_as(&format!("{SELECT} ORDER BY s.is_default DESC, s.start_time, s.name"))
        .fetch_all(ctx.tx.conn())
        .await?;
    ctx.commit().await?;
    Ok(Json(rows))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateShift {
    pub name: String,
    pub start_time: String,
    pub end_time: String,
    #[serde(default)]
    pub grace_minutes: Option<i32>,
    #[serde(default)]
    pub weekly_off: Option<Vec<i16>>,
    #[serde(default)]
    pub is_default: bool,
}

#[utoipa::path(post, path = "/api/v1/shifts", tag = "hr", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")), request_body = CreateShift,
    responses((status = 201, body = Shift), (status = 403), (status = 422)))]
pub async fn create(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Json(req): Json<CreateShift>,
) -> AppResult<(StatusCode, Json<Shift>)> {
    ctx.principal.require(&HR_SHIFTS_MANAGE)?;
    let name = clean_required("name", &req.name, 100)?;
    let start = parse_time("start_time", &req.start_time)?;
    let end = parse_time("end_time", &req.end_time)?;
    if start == end {
        return Err(invalid("end_time", "must differ from the start time"));
    }
    let grace = check_grace(req.grace_minutes.unwrap_or(10))?;
    let off = clean_days(req.weekly_off.as_deref().unwrap_or(&[0]))?;
    if req.is_default {
        sqlx::query("UPDATE shifts SET is_default = false WHERE is_default").execute(ctx.tx.conn()).await?;
    }
    let id: Uuid = match sqlx::query_scalar(
        "INSERT INTO shifts (company_id, name, start_time, end_time, grace_minutes, weekly_off, is_default)
         VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id",
    )
    .bind(ctx.company_id())
    .bind(&name)
    .bind(start)
    .bind(end)
    .bind(grace)
    .bind(&off)
    .bind(req.is_default)
    .fetch_one(ctx.tx.conn())
    .await
    {
        Ok(id) => id,
        Err(e) if is_unique_violation(&e) => return Err(invalid("name", "a shift with this name already exists")),
        Err(e) => return Err(e.into()),
    };
    ctx.audit(&meta, "hr.shift.created", "shift", id, json!({ "name": name })).await?;
    let s = load(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(s)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateShift {
    pub version: i32,
    pub name: Option<String>,
    pub start_time: Option<String>,
    pub end_time: Option<String>,
    pub grace_minutes: Option<i32>,
    pub weekly_off: Option<Vec<i16>>,
    /// Only `true` is accepted: make this the default shift.
    pub is_default: Option<bool>,
}

#[utoipa::path(patch, path = "/api/v1/shifts/{id}", tag = "hr", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    request_body = UpdateShift,
    responses((status = 200, body = Shift), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn update(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<UpdateShift>,
) -> AppResult<Json<Shift>> {
    ctx.principal.require(&HR_SHIFTS_MANAGE)?;
    let before = load(&mut ctx, id).await?;
    if before.version != req.version {
        return Err(stale());
    }
    let name = match &req.name {
        Some(n) => clean_required("name", n, 100)?,
        None => before.name.clone(),
    };
    let start = match &req.start_time {
        Some(t) => parse_time("start_time", t)?,
        None => before.start_time,
    };
    let end = match &req.end_time {
        Some(t) => parse_time("end_time", t)?,
        None => before.end_time,
    };
    if start == end {
        return Err(invalid("end_time", "must differ from the start time"));
    }
    let grace = check_grace(req.grace_minutes.unwrap_or(before.grace_minutes))?;
    let off = match &req.weekly_off {
        Some(d) => clean_days(d)?,
        None => before.weekly_off.clone(),
    };
    let make_default = match req.is_default {
        Some(true) => !before.is_default,
        Some(false) if before.is_default => {
            return Err(invalid("is_default", "make another shift the default instead"));
        }
        _ => false,
    };
    if make_default {
        sqlx::query("UPDATE shifts SET is_default = false WHERE is_default").execute(ctx.tx.conn()).await?;
    }
    let r = sqlx::query(
        "UPDATE shifts SET name = $2, start_time = $3, end_time = $4, grace_minutes = $5, weekly_off = $6,
                is_default = is_default OR $7
          WHERE id = $1 AND version = $8",
    )
    .bind(id)
    .bind(&name)
    .bind(start)
    .bind(end)
    .bind(grace)
    .bind(&off)
    .bind(make_default)
    .bind(req.version)
    .execute(ctx.tx.conn())
    .await;
    match r {
        Ok(r) if r.rows_affected() == 0 => return Err(stale()),
        Ok(_) => {}
        Err(e) if is_unique_violation(&e) => return Err(invalid("name", "a shift with this name already exists")),
        Err(e) => return Err(e.into()),
    }
    let mut changes = serde_json::Map::new();
    diff(&mut changes, "name", json!(before.name), json!(name));
    diff(
        &mut changes,
        "start_time",
        json!(before.start_time.format("%H:%M").to_string()),
        json!(start.format("%H:%M").to_string()),
    );
    diff(
        &mut changes,
        "end_time",
        json!(before.end_time.format("%H:%M").to_string()),
        json!(end.format("%H:%M").to_string()),
    );
    diff(&mut changes, "grace_minutes", json!(before.grace_minutes), json!(grace));
    diff(&mut changes, "weekly_off", json!(before.weekly_off), json!(off));
    if make_default {
        changes.insert("is_default".into(), json!({ "from": false, "to": true }));
    }
    if !changes.is_empty() {
        ctx.audit(&meta, "hr.shift.updated", "shift", id, changes.into()).await?;
    }
    let s = load(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(s))
}

#[utoipa::path(delete, path = "/api/v1/shifts/{id}", tag = "hr", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    responses((status = 204), (status = 403), (status = 404), (status = 409)))]
pub async fn delete(mut ctx: CompanyCtx, meta: ClientMeta, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    ctx.principal.require(&HR_SHIFTS_MANAGE)?;
    let s = load(&mut ctx, id).await?;
    if s.is_default {
        return Err(AppError::Conflict(
            "the default shift cannot be deleted; make another shift the default first".into(),
        ));
    }
    if s.member_count > 0 {
        return Err(AppError::Conflict(format!("{} people work this shift; move them first", s.member_count)));
    }
    // Profiles of people who have left may still point at it.
    sqlx::query("UPDATE employee_profiles SET shift_id = NULL WHERE shift_id = $1")
        .bind(id)
        .execute(ctx.tx.conn())
        .await?;
    sqlx::query("DELETE FROM shifts WHERE id = $1").bind(id).execute(ctx.tx.conn()).await?;
    ctx.audit(&meta, "hr.shift.deleted", "shift", id, json!({ "name": s.name })).await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
