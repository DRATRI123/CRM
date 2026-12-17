//! Compensation history. Amounts are encrypted with the data key before they
//! reach the database and only ever decrypted for callers whose
//! `hr.salary.view` covers the person (or the person themself). Audit rows
//! record that a change happened, never the amount.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;
use uuid::Uuid;

use super::subject;
use crate::{
    auth::invalid,
    authz::catalog::{HR_SALARY_EDIT, HR_SALARY_VIEW},
    company::{CompanyCtx, clean_optional},
    crypto,
    error::{AppError, AppResult},
    http::{AppState, client::ClientMeta},
};

/// The encrypted payload.
#[derive(Debug, Serialize, Deserialize)]
struct Sealed {
    amount: String,
    currency: String,
    frequency: String,
    note: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Compensation {
    pub id: Uuid,
    pub effective_from: NaiveDate,
    /// Decimal string, e.g. `"45000.00"`.
    pub amount: String,
    pub currency: String,
    /// `monthly`, `annual` or `hourly`.
    pub frequency: String,
    pub note: Option<String>,
    pub recorded_by_name: Option<String>,
    pub created_at: DateTime<Utc>,
}

/// Normalise a positive money amount with at most two decimals.
pub fn clean_amount(raw: &str) -> AppResult<String> {
    let s = raw.trim().replace(',', "");
    let (whole, frac) = s.split_once('.').unwrap_or((&s, ""));
    let ok = !whole.is_empty()
        && whole.len() <= 12
        && whole.bytes().all(|b| b.is_ascii_digit())
        && frac.len() <= 2
        && frac.bytes().all(|b| b.is_ascii_digit());
    if !ok {
        return Err(invalid("amount", "must be a number with at most two decimals"));
    }
    let whole = whole.trim_start_matches('0');
    let whole = if whole.is_empty() { "0" } else { whole };
    let out = format!("{whole}.{frac:0<2}");
    if out == "0.00" {
        return Err(invalid("amount", "must be more than zero"));
    }
    Ok(out)
}

type SealedRow = (Uuid, NaiveDate, Vec<u8>, Option<String>, DateTime<Utc>);

/// Salary history, newest first.
#[utoipa::path(get, path = "/api/v1/employees/{id}/compensation", tag = "hr", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path, description = "Membership id")),
    responses((status = 200, body = Vec<Compensation>), (status = 403), (status = 404)))]
pub async fn list(
    State(state): State<AppState>,
    mut ctx: CompanyCtx,
    Path(id): Path<Uuid>,
) -> AppResult<Json<Vec<Compensation>>> {
    let s = subject(&mut ctx, id).await?;
    if !s.self_or(&ctx, &HR_SALARY_VIEW) {
        return Err(AppError::Forbidden("`hr.salary.view` does not cover this person".into()));
    }
    let rows: Vec<SealedRow> = sqlx::query_as(
        "SELECT c.id, c.effective_from, c.ciphertext, u.full_name, c.created_at
           FROM employee_compensation c LEFT JOIN users u ON u.id = c.recorded_by
          WHERE c.membership_id = $1
          ORDER BY c.effective_from DESC, c.created_at DESC",
    )
    .bind(id)
    .fetch_all(ctx.tx.conn())
    .await?;
    let key = &state.config.auth.data_key;
    let out = rows
        .into_iter()
        .map(|(id, effective_from, blob, recorded_by_name, created_at)| {
            let plain = crypto::decrypt(key, &blob)?;
            let s: Sealed = serde_json::from_slice(&plain).map_err(anyhow::Error::from)?;
            Ok(Compensation {
                id,
                effective_from,
                amount: s.amount,
                currency: s.currency,
                frequency: s.frequency,
                note: s.note,
                recorded_by_name,
                created_at,
            })
        })
        .collect::<Result<Vec<_>, anyhow::Error>>()?;
    ctx.commit().await?;
    Ok(Json(out))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct RecordCompensation {
    pub effective_from: NaiveDate,
    pub amount: String,
    /// ISO 4217; defaults to the company currency.
    #[serde(default)]
    pub currency: Option<String>,
    pub frequency: String,
    #[serde(default)]
    pub note: Option<String>,
}

/// Record a salary change. Nobody sets their own salary (owners excepted).
#[utoipa::path(post, path = "/api/v1/employees/{id}/compensation", tag = "hr", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path, description = "Membership id")),
    request_body = RecordCompensation,
    responses((status = 201, body = Compensation), (status = 403), (status = 404), (status = 422)))]
pub async fn create(
    State(state): State<AppState>,
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<RecordCompensation>,
) -> AppResult<(StatusCode, Json<Compensation>)> {
    let s = subject(&mut ctx, id).await?;
    s.others_only(&ctx, &HR_SALARY_EDIT)?;
    let amount = clean_amount(&req.amount)?;
    let currency = match req.currency.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
        Some(c) if c.len() == 3 && c.bytes().all(|b| b.is_ascii_alphabetic()) => c.to_uppercase(),
        Some(_) => return Err(invalid("currency", "must be a 3-letter currency code")),
        None => {
            sqlx::query_scalar("SELECT currency FROM companies WHERE id = $1")
                .bind(ctx.company_id())
                .fetch_one(ctx.tx.conn())
                .await?
        }
    };
    if !["monthly", "annual", "hourly"].contains(&req.frequency.as_str()) {
        return Err(invalid("frequency", "must be monthly, annual or hourly"));
    }
    let note = clean_optional("note", req.note.as_deref().unwrap_or(""), 300)?;
    let sealed = Sealed { amount, currency, frequency: req.frequency.clone(), note };
    let plain = serde_json::to_vec(&sealed).map_err(anyhow::Error::from)?;
    let blob = crypto::encrypt(&state.config.auth.data_key, &plain);
    let (cid, created_at): (Uuid, DateTime<Utc>) = sqlx::query_as(
        "INSERT INTO employee_compensation (company_id, membership_id, effective_from, ciphertext, key_id, recorded_by)
         VALUES ($1, $2, $3, $4, $5, $6) RETURNING id, created_at",
    )
    .bind(ctx.company_id())
    .bind(id)
    .bind(req.effective_from)
    .bind(&blob)
    .bind(&state.config.auth.data_key_id)
    .bind(ctx.user.user_id)
    .fetch_one(ctx.tx.conn())
    .await?;
    ctx.audit(&meta, "hr.compensation.recorded", "membership", id, json!({ "effective_from": req.effective_from }))
        .await?;
    let recorded_by_name: Option<String> = sqlx::query_scalar("SELECT full_name FROM users WHERE id = $1")
        .bind(ctx.user.user_id)
        .fetch_optional(ctx.tx.conn())
        .await?;
    ctx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(Compensation {
            id: cid,
            effective_from: req.effective_from,
            amount: sealed.amount,
            currency: sealed.currency,
            frequency: sealed.frequency,
            note: sealed.note,
            recorded_by_name,
            created_at,
        }),
    ))
}

#[cfg(test)]
mod tests {
    use super::clean_amount;

    #[test]
    fn amounts_are_normalised() {
        assert_eq!(clean_amount("45000").unwrap(), "45000.00");
        assert_eq!(clean_amount(" 1,20,000.5 ").unwrap(), "120000.50");
        assert_eq!(clean_amount("007.25").unwrap(), "7.25");
        assert!(clean_amount("0").is_err());
        assert!(clean_amount("-5").is_err());
        assert!(clean_amount("1.234").is_err());
        assert!(clean_amount("abc").is_err());
        assert!(clean_amount("").is_err());
    }
}
