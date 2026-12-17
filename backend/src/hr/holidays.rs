//! Holiday calendar: company-wide or for one branch.

use axum::{
    Json,
    extract::{Path, Query},
    http::StatusCode,
};
use chrono::{Datelike, NaiveDate};
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::{is_unique_violation, local_now};
use crate::{
    auth::invalid,
    authz::catalog::HR_HOLIDAYS_MANAGE,
    company::{CompanyCtx, clean_required},
    error::{AppError, AppResult},
    http::client::ClientMeta,
};

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct Holiday {
    pub id: Uuid,
    pub on_date: NaiveDate,
    pub name: String,
    /// `null` = every branch.
    pub branch_id: Option<Uuid>,
    pub branch_name: Option<String>,
    pub is_optional: bool,
}

const SELECT: &str = "SELECT h.id, h.on_date, h.name, h.branch_id, b.name AS branch_name, h.is_optional
   FROM holidays h LEFT JOIN branches b ON b.id = h.branch_id";

#[derive(Debug, Deserialize, IntoParams)]
pub struct HolidayQuery {
    /// Calendar year; defaults to the current one.
    pub year: Option<i32>,
}

/// Holidays in a year (visible to every member).
#[utoipa::path(get, path = "/api/v1/holidays", tag = "hr", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), HolidayQuery),
    responses((status = 200, body = Vec<Holiday>)))]
pub async fn list(mut ctx: CompanyCtx, Query(q): Query<HolidayQuery>) -> AppResult<Json<Vec<Holiday>>> {
    let year = match q.year {
        Some(y) if (2000..=2100).contains(&y) => y,
        Some(_) => return Err(invalid("year", "must be between 2000 and 2100")),
        None => local_now(&mut ctx).await?.year(),
    };
    let rows = sqlx::query_as(&format!(
        "{SELECT} WHERE h.on_date >= make_date($1, 1, 1) AND h.on_date < make_date($1 + 1, 1, 1)
          ORDER BY h.on_date, b.name NULLS FIRST"
    ))
    .bind(year)
    .fetch_all(ctx.tx.conn())
    .await?;
    ctx.commit().await?;
    Ok(Json(rows))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateHoliday {
    pub on_date: NaiveDate,
    pub name: String,
    #[serde(default)]
    pub branch_id: Option<Uuid>,
    #[serde(default)]
    pub is_optional: bool,
}

#[utoipa::path(post, path = "/api/v1/holidays", tag = "hr", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")), request_body = CreateHoliday,
    responses((status = 201, body = Holiday), (status = 403), (status = 422)))]
pub async fn create(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Json(req): Json<CreateHoliday>,
) -> AppResult<(StatusCode, Json<Holiday>)> {
    ctx.principal.require(&HR_HOLIDAYS_MANAGE)?;
    let name = clean_required("name", &req.name, 120)?;
    if !(2000..=2100).contains(&req.on_date.year()) {
        return Err(invalid("on_date", "must be between 2000 and 2100"));
    }
    if let Some(b) = req.branch_id {
        let ok: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM branches WHERE id = $1 AND deleted_at IS NULL)")
                .bind(b)
                .fetch_one(ctx.tx.conn())
                .await?;
        if !ok {
            return Err(invalid("branch_id", "no such branch"));
        }
    }
    let id: Uuid = match sqlx::query_scalar(
        "INSERT INTO holidays (company_id, on_date, name, branch_id, is_optional) VALUES ($1, $2, $3, $4, $5) RETURNING id",
    )
    .bind(ctx.company_id())
    .bind(req.on_date)
    .bind(&name)
    .bind(req.branch_id)
    .bind(req.is_optional)
    .fetch_one(ctx.tx.conn())
    .await
    {
        Ok(id) => id,
        Err(e) if is_unique_violation(&e) => return Err(invalid("on_date", "there is already a holiday on this date")),
        Err(e) => return Err(e.into()),
    };
    ctx.audit(&meta, "hr.holiday.created", "holiday", id, json!({ "name": name, "on_date": req.on_date })).await?;
    let h: Holiday = sqlx::query_as(&format!("{SELECT} WHERE h.id = $1")).bind(id).fetch_one(ctx.tx.conn()).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(h)))
}

#[utoipa::path(delete, path = "/api/v1/holidays/{id}", tag = "hr", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    responses((status = 204), (status = 403), (status = 404)))]
pub async fn delete(mut ctx: CompanyCtx, meta: ClientMeta, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    ctx.principal.require(&HR_HOLIDAYS_MANAGE)?;
    let row: Option<(String, NaiveDate)> = sqlx::query_as("DELETE FROM holidays WHERE id = $1 RETURNING name, on_date")
        .bind(id)
        .fetch_optional(ctx.tx.conn())
        .await?;
    let (name, on_date) = row.ok_or(AppError::NotFound)?;
    ctx.audit(&meta, "hr.holiday.deleted", "holiday", id, json!({ "name": name, "on_date": on_date })).await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
