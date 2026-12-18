//! Custom fields on built-in records (Phase 7b).
//!
//! Each built-in record type has a hidden module (`custom_modules.entity`)
//! that holds its custom field definitions and form layout. Builders manage
//! it through the ordinary field and layout endpoints, addressed by the
//! entity name (`/custom/modules/customer/fields`, …). Values live in the
//! record table's `custom_data` column and go through the same checks as
//! module records: types, formulas, visibility, required, links and unique
//! values. The record handlers call [`apply`] on writes, [`filter_ids`] for
//! list filters and [`refs`] to label linked users, customers and records.

use std::collections::HashMap;

use axum::{Json, extract::Path};
use serde::Serialize;
use serde_json::{Map, Value};
use sqlx::{Postgres, QueryBuilder};
use utoipa::ToSchema;
use uuid::Uuid;

use super::{
    Field, MODULE_SELECT, Module, can_manage, load_fields,
    records::{RefLabel, build_data, parse_filters, push_field_filter, refs_for},
};
use crate::{
    auth::invalid,
    company::CompanyCtx,
    error::{AppError, AppResult},
};

/// A built-in record type that can carry custom fields.
#[derive(Debug)]
pub struct EntitySpec {
    pub key: &'static str,
    pub table: &'static str,
    /// SQL naming a row in messages.
    pub label: &'static str,
    pub name: &'static str,
    pub plural: &'static str,
    pub icon: &'static str,
    pub prefix: &'static str,
}

pub const ENTITIES: [EntitySpec; 4] = [
    EntitySpec {
        key: "lead",
        table: "leads",
        label: "full_name",
        name: "Lead",
        plural: "Leads",
        icon: "users",
        prefix: "LEAD",
    },
    EntitySpec {
        key: "customer",
        table: "customers",
        label: "display_name",
        name: "Customer",
        plural: "Customers",
        icon: "building",
        prefix: "CUST",
    },
    EntitySpec {
        key: "opportunity",
        table: "opportunities",
        label: "title",
        name: "Opportunity",
        plural: "Opportunities",
        icon: "briefcase",
        prefix: "OPP",
    },
    EntitySpec {
        key: "task",
        table: "tasks",
        label: "title",
        name: "Task",
        plural: "Tasks",
        icon: "clipboard",
        prefix: "TASK",
    },
];

pub fn spec(key: &str) -> Option<&'static EntitySpec> {
    ENTITIES.iter().find(|e| e.key == key)
}

/// Create the entity's hidden module if it does not exist yet.
pub async fn ensure_module(ctx: &mut CompanyCtx, key: &str) -> AppResult<()> {
    let e = spec(key).ok_or(AppError::NotFound)?;
    sqlx::query(
        "INSERT INTO custom_modules (company_id, key, name, plural_name, icon, number_prefix, entity, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $2, $7)
         ON CONFLICT DO NOTHING",
    )
    .bind(ctx.company_id())
    .bind(e.key)
    .bind(e.name)
    .bind(e.plural)
    .bind(e.icon)
    .bind(e.prefix)
    .bind(ctx.user.user_id)
    .execute(ctx.tx.conn())
    .await?;
    Ok(())
}

/// The entity's module and active fields, if any were ever defined.
async fn definition(ctx: &mut CompanyCtx, entity: &str) -> AppResult<Option<(Module, Vec<Field>)>> {
    let m: Option<Module> = sqlx::query_as(&format!("{MODULE_SELECT} WHERE m.deleted_at IS NULL AND m.entity = $1"))
        .bind(entity)
        .fetch_optional(ctx.tx.conn())
        .await?;
    let Some(m) = m else { return Ok(None) };
    let mut fields = load_fields(ctx, m.id, false).await?;
    fields.sort_by_key(|f| f.position);
    Ok(Some((m, fields)))
}

/// Active custom fields of a built-in record type, in layout order.
pub async fn fields_of(ctx: &mut CompanyCtx, entity: &str) -> AppResult<Vec<crate::custom::Field>> {
    Ok(definition(ctx, entity).await?.map(|(_, f)| f).unwrap_or_default())
}

#[derive(Debug, Serialize, ToSchema)]
pub struct EntitySummary {
    /// `lead`, `customer`, `opportunity` or `task`.
    pub entity: String,
    pub field_count: i64,
}

pub async fn summaries(ctx: &mut CompanyCtx) -> AppResult<Vec<EntitySummary>> {
    let counts: Vec<(String, i64)> = sqlx::query_as(
        "SELECT m.entity, count(f.id) FROM custom_modules m
           LEFT JOIN custom_fields f ON f.module_id = m.id AND f.archived_at IS NULL
          WHERE m.entity IS NOT NULL AND m.deleted_at IS NULL GROUP BY m.entity",
    )
    .fetch_all(ctx.tx.conn())
    .await?;
    Ok(ENTITIES
        .iter()
        .map(|e| EntitySummary {
            entity: e.key.into(),
            field_count: counts.iter().find(|(k, _)| k == e.key).map(|(_, n)| *n).unwrap_or(0),
        })
        .collect())
}

/// What a form needs to show a record type's custom fields.
#[derive(Debug, Serialize, ToSchema)]
pub struct EntityFields {
    pub entity: String,
    /// Active fields in position order.
    pub fields: Vec<Field>,
    /// Form sections; see the module layout.
    #[schema(value_type = Vec<super::LayoutSection>)]
    pub layout: Value,
    /// Whether the caller may add and change these fields.
    pub can_manage: bool,
}

#[utoipa::path(get, path = "/api/v1/custom/entities/{entity}", tag = "custom", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"),
        ("entity" = String, Path, description = "`lead`, `customer`, `opportunity` or `task`")),
    responses((status = 200, body = EntityFields), (status = 404)))]
pub async fn fields(mut ctx: CompanyCtx, Path(entity): Path<String>) -> AppResult<Json<EntityFields>> {
    let e = spec(&entity).ok_or(AppError::NotFound)?;
    let (fields, layout) = match definition(&mut ctx, e.key).await? {
        Some((m, f)) => (f, m.layout),
        None => (Vec::new(), Value::Array(Vec::new())),
    };
    let manage = can_manage(&ctx);
    ctx.commit().await?;
    Ok(Json(EntityFields { entity: e.key.into(), fields, layout, can_manage: manage }))
}

/// The record's custom values after applying `patch` (when given). Errors
/// are keyed `custom.<field key>`. Without a patch the values stay as they
/// are, so other edits (moving a card, changing status) are never blocked
/// by a field added later.
pub async fn apply(
    ctx: &mut CompanyCtx,
    entity: &str,
    current: &Value,
    patch: Option<&Map<String, Value>>,
    self_id: Option<Uuid>,
) -> AppResult<Value> {
    let Some(patch) = patch else { return Ok(current.clone()) };
    let data = current.as_object().cloned().unwrap_or_default();
    let Some((m, fields)) = definition(ctx, entity).await? else {
        if let Some(k) = patch.keys().next() {
            return Err(invalid(&format!("custom.{k}"), "is not a field of this record type"));
        }
        return Ok(current.clone());
    };
    Ok(Value::Object(build_data(ctx, &m, &fields, data, patch, self_id).await?))
}

/// Ids of the records whose custom values pass `raw` (a JSON list of
/// conditions on custom field keys), or `None` when there is no filter.
pub async fn filter_ids(ctx: &mut CompanyCtx, entity: &str, raw: Option<&str>) -> AppResult<Option<Vec<Uuid>>> {
    let conds = parse_filters(raw).map_err(|_| invalid("custom", "must be a JSON list of at most 20 filters"))?;
    if conds.is_empty() {
        return Ok(None);
    }
    let e = spec(entity).ok_or(AppError::NotFound)?;
    let fields = definition(ctx, entity).await?.map(|(_, f)| f).unwrap_or_default();
    let mut qb = QueryBuilder::<Postgres>::new(format!("SELECT id FROM {} WHERE deleted_at IS NULL", e.table));
    for c in &conds {
        push_field_filter(&mut qb, &fields, "custom_data", c).map_err(|m| invalid("custom", &m))?;
    }
    let ids: Vec<Uuid> = qb.build_query_scalar().fetch_all(ctx.tx.conn()).await?;
    Ok(Some(ids))
}

/// Labels of the users, customers and records a record's custom values link to.
pub async fn refs(ctx: &mut CompanyCtx, entity: &str, data: &Value) -> AppResult<HashMap<Uuid, RefLabel>> {
    let linked = data.as_object().is_some_and(|d| !d.is_empty());
    if !linked {
        return Ok(HashMap::new());
    }
    let Some((_, fields)) = definition(ctx, entity).await? else { return Ok(HashMap::new()) };
    if !fields.iter().any(|f| f.field_type == "user" || f.field_type == "relation") {
        return Ok(HashMap::new());
    }
    refs_for(ctx, &fields, &[data]).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn specs() {
        assert_eq!(spec("customer").unwrap().table, "customers");
        assert!(spec("vendor").is_none());
        assert_eq!(ENTITIES.len(), 4);
        for e in &ENTITIES {
            assert!(super::super::modules::ICONS.contains(&e.icon));
        }
    }
}
