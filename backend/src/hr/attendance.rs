//! Attendance: self check-in / check-out on the company's local calendar,
//! lateness against the person's shift, team views and HR corrections.

use axum::{
    Json,
    extract::{Query, State},
};
use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::{hhmm, holidays_between, local_now, shift_for, subject};
use crate::{
    auth::invalid,
    authz::catalog::{HR_ATTENDANCE_EDIT, HR_ATTENDANCE_VIEW},
    company::{CompanyCtx, clean_optional, stale},
    error::{AppError, AppResult},
    http::{AppState, client::ClientMeta},
};

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct AttendanceRecord {
    pub id: Uuid,
    pub membership_id: Uuid,
    pub full_name: String,
    pub work_date: NaiveDate,
    pub check_in: Option<DateTime<Utc>>,
    pub check_out: Option<DateTime<Utc>>,
    pub is_late: bool,
    /// `self` or `manual` (corrected by HR).
    pub source: String,
    pub note: Option<String>,
    pub worked_minutes: Option<i64>,
    pub version: i32,
}

const SELECT: &str = "SELECT a.id, a.membership_id, u.full_name, a.work_date, a.check_in, a.check_out, a.is_late,
        a.source, a.note, a.version,
        (extract(epoch FROM (a.check_out - a.check_in)) / 60)::bigint AS worked_minutes
   FROM attendance_records a
   JOIN company_memberships m ON m.id = a.membership_id
   JOIN users u ON u.id = m.user_id";

#[derive(Debug, Serialize, ToSchema)]
pub struct ShiftSummary {
    pub name: String,
    #[serde(with = "hhmm")]
    #[schema(value_type = String)]
    pub start_time: chrono::NaiveTime,
    #[serde(with = "hhmm")]
    #[schema(value_type = String)]
    pub end_time: chrono::NaiveTime,
    pub grace_minutes: i32,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Today {
    pub work_date: NaiveDate,
    pub record: Option<AttendanceRecord>,
    pub shift: Option<ShiftSummary>,
    /// Today is one of the person's weekly days off.
    pub is_day_off: bool,
    /// Name of today's holiday, if any.
    pub holiday: Option<String>,
}

async fn today_for(ctx: &mut CompanyCtx) -> AppResult<Today> {
    let now = local_now(ctx).await?;
    let date = now.date();
    let me = ctx.principal.membership_id;
    let shift = shift_for(ctx, me).await?;
    let is_day_off = super::weekly_off(shift.as_ref()).contains(&(date.weekday().num_days_from_sunday() as i16));
    let holiday: Option<String> = sqlx::query_scalar(
        "SELECT name FROM holidays WHERE on_date = $1 AND (branch_id IS NULL OR branch_id = $2)
          ORDER BY branch_id NULLS LAST LIMIT 1",
    )
    .bind(date)
    .bind(ctx.principal.branch_id)
    .fetch_optional(ctx.tx.conn())
    .await?;
    let record = sqlx::query_as(&format!("{SELECT} WHERE a.membership_id = $1 AND a.work_date = $2"))
        .bind(me)
        .bind(date)
        .fetch_optional(ctx.tx.conn())
        .await?;
    Ok(Today {
        work_date: date,
        record,
        shift: shift.map(|s| ShiftSummary {
            name: s.name,
            start_time: s.start_time,
            end_time: s.end_time,
            grace_minutes: s.grace_minutes,
        }),
        is_day_off,
        holiday,
    })
}

/// The caller's attendance for today.
#[utoipa::path(get, path = "/api/v1/attendance/today", tag = "hr", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 200, body = Today)))]
pub async fn today(mut ctx: CompanyCtx) -> AppResult<Json<Today>> {
    let t = today_for(&mut ctx).await?;
    ctx.commit().await?;
    Ok(Json(t))
}

/// Check in for today. Late when after the shift start plus grace.
#[utoipa::path(post, path = "/api/v1/attendance/check-in", tag = "hr", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 200, body = Today), (status = 409)))]
pub async fn check_in(State(state): State<AppState>, mut ctx: CompanyCtx, meta: ClientMeta) -> AppResult<Json<Today>> {
    let key = format!("checkin:{}", ctx.principal.membership_id);
    state.limiter.hit(&key, 10, std::time::Duration::from_secs(60)).await?;
    let now = local_now(&mut ctx).await?;
    let me = ctx.principal.membership_id;
    let shift = shift_for(&mut ctx, me).await?;
    let is_late =
        shift.as_ref().is_some_and(|s| now.time() > s.start_time + Duration::minutes(i64::from(s.grace_minutes)));
    let id: Option<Uuid> = sqlx::query_scalar(
        "INSERT INTO attendance_records (company_id, membership_id, work_date, check_in, is_late)
         VALUES ($1, $2, $3, now(), $4)
         ON CONFLICT (membership_id, work_date) DO NOTHING RETURNING id",
    )
    .bind(ctx.company_id())
    .bind(me)
    .bind(now.date())
    .bind(is_late)
    .fetch_optional(ctx.tx.conn())
    .await?;
    let Some(id) = id else { return Err(AppError::Conflict("you have already checked in today".into())) };
    ctx.audit(
        &meta,
        "hr.attendance.checked_in",
        "attendance",
        id,
        json!({ "work_date": now.date(), "is_late": is_late }),
    )
    .await?;
    let t = today_for(&mut ctx).await?;
    ctx.commit().await?;
    Ok(Json(t))
}

/// Check out for today.
#[utoipa::path(post, path = "/api/v1/attendance/check-out", tag = "hr", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 200, body = Today), (status = 409)))]
pub async fn check_out(mut ctx: CompanyCtx, meta: ClientMeta) -> AppResult<Json<Today>> {
    let date = local_now(&mut ctx).await?.date();
    let id: Option<Uuid> = sqlx::query_scalar(
        "UPDATE attendance_records SET check_out = now()
          WHERE membership_id = $1 AND work_date = $2 AND check_in IS NOT NULL AND check_out IS NULL
          RETURNING id",
    )
    .bind(ctx.principal.membership_id)
    .bind(date)
    .fetch_optional(ctx.tx.conn())
    .await?;
    let Some(id) = id else {
        return Err(AppError::Conflict("there is no open check-in for today".into()));
    };
    ctx.audit(&meta, "hr.attendance.checked_out", "attendance", id, json!({ "work_date": date })).await?;
    let t = today_for(&mut ctx).await?;
    ctx.commit().await?;
    Ok(Json(t))
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct AttendanceQuery {
    pub from: NaiveDate,
    pub to: NaiveDate,
    /// One person; omit for everyone `hr.attendance.view` covers.
    pub membership_id: Option<Uuid>,
}

/// Attendance in a date range (at most 62 days). Without
/// `hr.attendance.view` only the caller's own records are returned.
#[utoipa::path(get, path = "/api/v1/attendance", tag = "hr", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), AttendanceQuery),
    responses((status = 200, body = Vec<AttendanceRecord>), (status = 403), (status = 422)))]
pub async fn list(mut ctx: CompanyCtx, Query(q): Query<AttendanceQuery>) -> AppResult<Json<Vec<AttendanceRecord>>> {
    if q.to < q.from || (q.to - q.from).num_days() > 62 {
        return Err(invalid("to", "the range must be 0–62 days"));
    }
    let filter = ctx.principal.decide(&HR_ATTENDANCE_VIEW).scope_filter(&ctx.principal);
    if let Some(m) = q.membership_id {
        let s = subject(&mut ctx, m).await?;
        if !s.self_or(&ctx, &HR_ATTENDANCE_VIEW) {
            return Err(AppError::Forbidden("`hr.attendance.view` does not cover this person".into()));
        }
    }
    let rows = sqlx::query_as(&format!(
        "{SELECT}
          WHERE a.work_date BETWEEN $1 AND $2
            AND ($3::uuid IS NULL OR a.membership_id = $3)
            AND (a.membership_id = $4 OR app_scope_permits($5, m.user_id, m.branch_id, m.department_id))
          ORDER BY a.work_date DESC, u.full_name"
    ))
    .bind(q.from)
    .bind(q.to)
    .bind(q.membership_id)
    .bind(ctx.principal.membership_id)
    .bind(filter)
    .fetch_all(ctx.tx.conn())
    .await?;
    ctx.commit().await?;
    Ok(Json(rows))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CorrectAttendance {
    pub membership_id: Uuid,
    pub work_date: NaiveDate,
    pub check_in: Option<DateTime<Utc>>,
    pub check_out: Option<DateTime<Utc>>,
    pub is_late: Option<bool>,
    /// Why the record was corrected (required).
    pub note: String,
    /// The record's version; omit when creating a missing day.
    pub version: Option<i32>,
}

/// check_in, check_out, is_late, version
type DayRow = (Option<DateTime<Utc>>, Option<DateTime<Utc>>, bool, i32);

/// Create or correct a day's record for someone else.
#[utoipa::path(put, path = "/api/v1/attendance", tag = "hr", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")), request_body = CorrectAttendance,
    responses((status = 200, body = AttendanceRecord), (status = 403), (status = 409), (status = 422)))]
pub async fn correct(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Json(req): Json<CorrectAttendance>,
) -> AppResult<Json<AttendanceRecord>> {
    let s = subject(&mut ctx, req.membership_id).await?;
    s.others_only(&ctx, &HR_ATTENDANCE_EDIT)?;
    let note = clean_optional("note", &req.note, 500)?.ok_or_else(|| invalid("note", "say why the record changed"))?;
    if req.check_out.is_some() && req.check_in.is_none() {
        return Err(invalid("check_in", "is required with a check-out time"));
    }
    if let (Some(i), Some(o)) = (req.check_in, req.check_out) {
        if o < i {
            return Err(invalid("check_out", "must be after the check-in"));
        }
        if o - i > Duration::hours(24) {
            return Err(invalid("check_out", "a day cannot exceed 24 hours"));
        }
    }
    let today = local_now(&mut ctx).await?.date();
    if req.work_date > today {
        return Err(invalid("work_date", "cannot be in the future"));
    }
    let before: Option<DayRow> = sqlx::query_as(
        "SELECT check_in, check_out, is_late, version FROM attendance_records WHERE membership_id = $1 AND work_date = $2",
    )
    .bind(req.membership_id)
    .bind(req.work_date)
    .fetch_optional(ctx.tx.conn())
    .await?;
    let is_late = req.is_late.unwrap_or(before.as_ref().is_some_and(|b| b.2));
    let id: Uuid = match (&before, req.version) {
        (Some((.., v)), Some(rv)) if *v == rv => sqlx::query_scalar(
            "UPDATE attendance_records SET check_in = $3, check_out = $4, is_late = $5, note = $6, source = 'manual',
                    edited_by = $7
              WHERE membership_id = $1 AND work_date = $2 AND version = $8 RETURNING id",
        )
        .bind(req.membership_id)
        .bind(req.work_date)
        .bind(req.check_in)
        .bind(req.check_out)
        .bind(is_late)
        .bind(&note)
        .bind(ctx.user.user_id)
        .bind(rv)
        .fetch_optional(ctx.tx.conn())
        .await?
        .ok_or_else(stale)?,
        (Some(_), _) => return Err(stale()),
        (None, Some(_)) => return Err(stale()),
        (None, None) => sqlx::query_scalar(
            "INSERT INTO attendance_records (company_id, membership_id, work_date, check_in, check_out, is_late, source,
                    note, edited_by)
             VALUES ($1, $2, $3, $4, $5, $6, 'manual', $7, $8) RETURNING id",
        )
        .bind(ctx.company_id())
        .bind(req.membership_id)
        .bind(req.work_date)
        .bind(req.check_in)
        .bind(req.check_out)
        .bind(is_late)
        .bind(&note)
        .bind(ctx.user.user_id)
        .fetch_one(ctx.tx.conn())
        .await?,
    };
    ctx.audit(
        &meta,
        "hr.attendance.corrected",
        "attendance",
        id,
        json!({
            "member": s.full_name, "work_date": req.work_date, "note": note,
            "check_in": { "from": before.as_ref().and_then(|b| b.0), "to": req.check_in },
            "check_out": { "from": before.as_ref().and_then(|b| b.1), "to": req.check_out },
        }),
    )
    .await?;
    let r = sqlx::query_as(&format!("{SELECT} WHERE a.id = $1")).bind(id).fetch_one(ctx.tx.conn()).await?;
    ctx.commit().await?;
    Ok(Json(r))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct MonthSummary {
    pub membership_id: Uuid,
    pub year: i32,
    pub month: u32,
    /// Working days so far this month (excluding days off and holidays).
    pub working_days: i64,
    pub present_days: i64,
    pub late_days: i64,
    pub worked_minutes: i64,
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct SummaryQuery {
    pub membership_id: Option<Uuid>,
    pub year: i32,
    pub month: u32,
}

/// Monthly totals for one person (default: the caller).
#[utoipa::path(get, path = "/api/v1/attendance/summary", tag = "hr", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), SummaryQuery),
    responses((status = 200, body = MonthSummary), (status = 403), (status = 422)))]
pub async fn summary(mut ctx: CompanyCtx, Query(q): Query<SummaryQuery>) -> AppResult<Json<MonthSummary>> {
    let first = NaiveDate::from_ymd_opt(q.year, q.month, 1).ok_or_else(|| invalid("month", "is not a valid month"))?;
    let next = if q.month == 12 {
        NaiveDate::from_ymd_opt(q.year + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(q.year, q.month + 1, 1)
    }
    .ok_or_else(|| invalid("year", "is out of range"))?;
    let id = q.membership_id.unwrap_or(ctx.principal.membership_id);
    let s = subject(&mut ctx, id).await?;
    if !s.self_or(&ctx, &HR_ATTENDANCE_VIEW) {
        return Err(AppError::Forbidden("`hr.attendance.view` does not cover this person".into()));
    }
    let today = local_now(&mut ctx).await?.date();
    let last = (next - Duration::days(1)).min(today);
    let shift = shift_for(&mut ctx, id).await?;
    let off = super::weekly_off(shift.as_ref());
    let holidays = if last >= first { holidays_between(&mut ctx, s.branch_id, first, last).await? } else { vec![] };
    let working_days = if last >= first {
        first
            .iter_days()
            .take_while(|d| *d <= last)
            .filter(|d| !off.contains(&(d.weekday().num_days_from_sunday() as i16)) && !holidays.contains(d))
            .count() as i64
    } else {
        0
    };
    let (present, late, minutes): (i64, i64, Option<i64>) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE check_in IS NOT NULL), count(*) FILTER (WHERE is_late),
                sum(extract(epoch FROM (check_out - check_in)) / 60)::bigint
           FROM attendance_records WHERE membership_id = $1 AND work_date >= $2 AND work_date < $3",
    )
    .bind(id)
    .bind(first)
    .bind(next)
    .fetch_one(ctx.tx.conn())
    .await?;
    ctx.commit().await?;
    Ok(Json(MonthSummary {
        membership_id: id,
        year: q.year,
        month: q.month,
        working_days,
        present_days: present,
        late_days: late,
        worked_minutes: minutes.unwrap_or(0),
    }))
}
