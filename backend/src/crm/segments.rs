//! Saved customer segments: named, shared filters evaluated in SQL at query
//! time (so membership is always current and always limited to what the
//! person looking may see).

use axum::{Json, extract::Path, http::StatusCode};
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;
use uuid::Uuid;

use super::clean_tags;
use crate::{
    auth::invalid,
    authz::catalog::{CRM_CUSTOMERS_VIEW, CRM_SEGMENTS_MANAGE},
    company::{CompanyCtx, clean_optional, clean_required, stale},
    error::{AppError, AppResult},
    hr::is_unique_violation,
    http::client::ClientMeta,
};

/// Every condition is optional; all given conditions must hold.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Criteria {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// At least one of these tags.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags_any: Vec<String>,
    /// Every one of these tags.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags_all: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_user_id: Option<Uuid>,
    /// Any address in this city (case-insensitive).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub city: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_after: Option<NaiveDate>,
    /// No logged interaction for at least this many days.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inactive_days: Option<i32>,
}

impl Criteria {
    pub fn clean(mut self) -> AppResult<Self> {
        if let Some(k) = &self.kind
            && k != "individual"
            && k != "business"
        {
            return Err(invalid("criteria.kind", "must be individual or business"));
        }
        if let Some(s) = &self.status
            && s != "active"
            && s != "inactive"
        {
            return Err(invalid("criteria.status", "must be active or inactive"));
        }
        self.tags_any = clean_tags(&self.tags_any)?;
        self.tags_all = clean_tags(&self.tags_all)?;
        self.city = clean_optional("criteria.city", self.city.as_deref().unwrap_or(""), 100)?;
        if let Some(d) = self.inactive_days
            && !(1..=3650).contains(&d)
        {
            return Err(invalid("criteria.inactive_days", "must be between 1 and 3650"));
        }
        if self == Criteria::default() {
            return Err(invalid("criteria", "add at least one condition"));
        }
        Ok(self)
    }

    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or_else(|_| json!({}))
    }
}

/// SQL predicate over `customers c` for criteria bound as `$n` (jsonb or NULL).
pub fn predicate(n: usize) -> String {
    let p = format!("${n}");
    format!(
        "({p}::jsonb IS NULL OR (
            ({p}->>'kind' IS NULL OR c.kind = {p}->>'kind')
        AND ({p}->>'status' IS NULL OR c.status = {p}->>'status')
        AND ({p}->'tags_any' IS NULL OR EXISTS (
                SELECT 1 FROM unnest(c.tags) t, jsonb_array_elements_text({p}->'tags_any') w WHERE lower(t) = lower(w)))
        AND ({p}->'tags_all' IS NULL OR NOT EXISTS (
                SELECT 1 FROM jsonb_array_elements_text({p}->'tags_all') w
                 WHERE NOT EXISTS (SELECT 1 FROM unnest(c.tags) t WHERE lower(t) = lower(w))))
        AND ({p}->>'source_id' IS NULL OR c.source_id = ({p}->>'source_id')::uuid)
        AND ({p}->>'owner_user_id' IS NULL OR c.owner_user_id = ({p}->>'owner_user_id')::uuid)
        AND ({p}->>'city' IS NULL OR EXISTS (
                SELECT 1 FROM customer_addresses a WHERE a.customer_id = c.id AND lower(a.address->>'city') = lower({p}->>'city')))
        AND ({p}->>'created_after' IS NULL OR c.created_at >= ({p}->>'created_after')::date)
        AND ({p}->>'inactive_days' IS NULL OR coalesce(c.last_activity_at, c.created_at)
                < now() - make_interval(days => ({p}->>'inactive_days')::int))
        ))"
    )
}

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct Segment {
    pub id: Uuid,
    pub name: String,
    pub description: Option<String>,
    #[sqlx(json)]
    pub criteria: Criteria,
    pub color: String,
    /// Customers in the segment that the caller may see.
    pub customer_count: i64,
    pub created_by_name: Option<String>,
    pub updated_at: DateTime<Utc>,
    pub version: i32,
}

async fn fetch(ctx: &mut CompanyCtx, id: Option<Uuid>) -> AppResult<Vec<Segment>> {
    let filter = ctx.principal.decide(&CRM_CUSTOMERS_VIEW).scope_filter(&ctx.principal);
    let rows = sqlx::query_as(&format!(
        "SELECT g.id, g.name, g.description, g.criteria, g.color, g.updated_at, g.version,
                u.full_name AS created_by_name,
                (SELECT count(*) FROM customers c
                  WHERE c.deleted_at IS NULL AND app_scope_permits($1, c.owner_user_id, c.branch_id, c.department_id)
                    AND {}) AS customer_count
           FROM crm_segments g LEFT JOIN users u ON u.id = g.created_by
          WHERE $2::uuid IS NULL OR g.id = $2
          ORDER BY lower(g.name)",
        predicate(3).replace("$3", "g.criteria")
    ))
    .bind(&filter)
    .bind(id)
    .fetch_all(ctx.tx.conn())
    .await?;
    Ok(rows)
}

#[utoipa::path(get, path = "/api/v1/segments", tag = "crm", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 200, body = Vec<Segment>), (status = 403)))]
pub async fn list(mut ctx: CompanyCtx) -> AppResult<Json<Vec<Segment>>> {
    ctx.principal.require(&CRM_CUSTOMERS_VIEW)?;
    let rows = fetch(&mut ctx, None).await?;
    ctx.commit().await?;
    Ok(Json(rows))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SegmentInput {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    pub criteria: Criteria,
    #[serde(default)]
    pub color: Option<String>,
    /// Required when updating.
    #[serde(default)]
    pub version: Option<i32>,
}

struct Clean {
    name: String,
    description: Option<String>,
    criteria: Value,
    color: String,
}

fn clean(req: SegmentInput) -> AppResult<Clean> {
    let color = req.color.unwrap_or_else(|| "#0F6E5F".into());
    if color.len() != 7 || !color.starts_with('#') || !color[1..].bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(invalid("color", "must be a #RRGGBB colour"));
    }
    Ok(Clean {
        name: clean_required("name", &req.name, 80)?,
        description: clean_optional("description", req.description.as_deref().unwrap_or(""), 300)?,
        criteria: req.criteria.clean()?.to_json(),
        color,
    })
}

fn name_taken(e: sqlx::Error) -> AppError {
    if is_unique_violation(&e) { invalid("name", "a segment with this name already exists") } else { e.into() }
}

#[utoipa::path(post, path = "/api/v1/segments", tag = "crm", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")), request_body = SegmentInput,
    responses((status = 201, body = Segment), (status = 403), (status = 422)))]
pub async fn create(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Json(req): Json<SegmentInput>,
) -> AppResult<(StatusCode, Json<Segment>)> {
    ctx.principal.require(&CRM_SEGMENTS_MANAGE)?;
    let c = clean(req)?;
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO crm_segments (company_id, name, description, criteria, color, created_by)
         VALUES ($1, $2, $3, $4, $5, $6) RETURNING id",
    )
    .bind(ctx.company_id())
    .bind(&c.name)
    .bind(&c.description)
    .bind(&c.criteria)
    .bind(&c.color)
    .bind(ctx.user.user_id)
    .fetch_one(ctx.tx.conn())
    .await
    .map_err(name_taken)?;
    ctx.audit(&meta, "crm.segment.created", "segment", id, json!({ "name": c.name, "criteria": c.criteria })).await?;
    let row = fetch(&mut ctx, Some(id)).await?.pop().ok_or(AppError::NotFound)?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(row)))
}

#[utoipa::path(patch, path = "/api/v1/segments/{id}", tag = "crm", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)), request_body = SegmentInput,
    responses((status = 200, body = Segment), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn update(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<SegmentInput>,
) -> AppResult<Json<Segment>> {
    ctx.principal.require(&CRM_SEGMENTS_MANAGE)?;
    let version = req.version.ok_or_else(|| invalid("version", "is required"))?;
    let c = clean(req)?;
    let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM crm_segments WHERE id = $1)")
        .bind(id)
        .fetch_one(ctx.tx.conn())
        .await?;
    if !exists {
        return Err(AppError::NotFound);
    }
    let n = sqlx::query(
        "UPDATE crm_segments SET name = $3, description = $4, criteria = $5, color = $6 WHERE id = $1 AND version = $2",
    )
    .bind(id)
    .bind(version)
    .bind(&c.name)
    .bind(&c.description)
    .bind(&c.criteria)
    .bind(&c.color)
    .execute(ctx.tx.conn())
    .await
    .map_err(name_taken)?
    .rows_affected();
    if n == 0 {
        return Err(stale());
    }
    ctx.audit(&meta, "crm.segment.updated", "segment", id, json!({ "name": c.name, "criteria": c.criteria })).await?;
    let row = fetch(&mut ctx, Some(id)).await?.pop().ok_or(AppError::NotFound)?;
    ctx.commit().await?;
    Ok(Json(row))
}

#[utoipa::path(delete, path = "/api/v1/segments/{id}", tag = "crm", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    responses((status = 204), (status = 403), (status = 404)))]
pub async fn delete(mut ctx: CompanyCtx, meta: ClientMeta, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    ctx.principal.require(&CRM_SEGMENTS_MANAGE)?;
    let name: Option<String> = sqlx::query_scalar("DELETE FROM crm_segments WHERE id = $1 RETURNING name")
        .bind(id)
        .fetch_optional(ctx.tx.conn())
        .await?;
    let name = name.ok_or(AppError::NotFound)?;
    ctx.audit(&meta, "crm.segment.deleted", "segment", id, json!({ "name": name })).await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn criteria_are_validated_and_compact() {
        let c: Criteria = serde_json::from_value(json!({"tags_any": [" vip "], "inactive_days": 30})).unwrap();
        let c = c.clean().unwrap();
        assert_eq!(c.to_json(), json!({"tags_any": ["vip"], "inactive_days": 30}));
        assert!(Criteria::default().clean().is_err());
        assert!(Criteria { kind: Some("alien".into()), ..Default::default() }.clean().is_err());
        assert!(Criteria { inactive_days: Some(0), ..Default::default() }.clean().is_err());
        assert!(serde_json::from_value::<Criteria>(json!({"drop_table": true})).is_err());
    }
}
