//! Modules: create and configure (name, icon, numbering, title field, form
//! layout, active), list the ones a person can open, delete.

use axum::{Json, extract::Path, http::StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use utoipa::ToSchema;
use uuid::Uuid;

use super::{
    Field, LayoutSection, MODULE_SELECT, Module, can_manage,
    entity::{EntitySummary, spec},
    load_fields, load_module, slug,
};
use crate::{
    auth::invalid,
    authz::catalog::{CUSTOM_MODULES_MANAGE, CUSTOM_RECORDS_CREATE, CUSTOM_RECORDS_VIEW},
    company::{CompanyCtx, clean_optional, clean_required, diff, nullable, stale},
    error::{AppError, AppResult},
    http::client::ClientMeta,
};

const MAX_MODULES: i64 = 50;
const MAX_SECTIONS: usize = 20;
pub const ICONS: [&str; 24] = [
    "box",
    "briefcase",
    "building",
    "calendar",
    "car",
    "clipboard",
    "file-text",
    "flask",
    "gift",
    "globe",
    "graduation-cap",
    "hammer",
    "heart-pulse",
    "home",
    "leaf",
    "map-pin",
    "package",
    "pill",
    "shopping-bag",
    "stethoscope",
    "tag",
    "truck",
    "users",
    "wrench",
];

#[derive(Debug, Serialize, ToSchema)]
pub struct ModuleList {
    pub data: Vec<Module>,
    /// Built-in record types (`lead`, `customer`, `opportunity`, `task`)
    /// with their custom field counts; builders only.
    pub entities: Vec<EntitySummary>,
    pub can_manage: bool,
}

#[utoipa::path(get, path = "/api/v1/custom/modules", tag = "custom", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 200, body = ModuleList), (status = 403)))]
pub async fn list(mut ctx: CompanyCtx) -> AppResult<Json<ModuleList>> {
    let manage = can_manage(&ctx);
    if !manage {
        ctx.principal.require(&CUSTOM_RECORDS_VIEW)?;
    }
    let data: Vec<Module> = sqlx::query_as(&format!(
        "{MODULE_SELECT} WHERE m.deleted_at IS NULL AND m.entity IS NULL AND ($1 OR m.is_active)
          ORDER BY lower(m.plural_name)"
    ))
    .bind(manage)
    .fetch_all(ctx.tx.conn())
    .await?;
    let entities = if manage { super::entity::summaries(&mut ctx).await? } else { Vec::new() };
    ctx.commit().await?;
    Ok(Json(ModuleList { data, entities, can_manage: manage }))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ModuleDetail {
    #[serde(flatten)]
    pub module: Module,
    /// Active fields first in position order; archived ones (builders only) last.
    pub fields: Vec<Field>,
    pub can_manage: bool,
    pub can_create: bool,
}

pub async fn detail(ctx: &mut CompanyCtx, module: Module) -> AppResult<ModuleDetail> {
    let manage = can_manage(ctx);
    let mut fields = load_fields(ctx, module.id, manage).await?;
    fields.sort_by_key(|f| (f.archived_at.is_some(), f.position));
    let can_create = module.is_active && ctx.principal.decide(&CUSTOM_RECORDS_CREATE).is_allowed();
    Ok(ModuleDetail { module, fields, can_manage: manage, can_create })
}

#[utoipa::path(get, path = "/api/v1/custom/modules/{key}", tag = "custom", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("key" = String, Path, description = "Module key or id")),
    responses((status = 200, body = ModuleDetail), (status = 403), (status = 404)))]
pub async fn get(mut ctx: CompanyCtx, Path(key): Path<String>) -> AppResult<Json<ModuleDetail>> {
    if !can_manage(&ctx) {
        ctx.principal.require(&CUSTOM_RECORDS_VIEW)?;
    }
    let m = load_module(&mut ctx, &key).await?;
    let d = detail(&mut ctx, m).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateModule {
    /// Singular, e.g. "Vendor".
    pub name: String,
    /// e.g. "Vendors".
    pub plural_name: String,
    /// Derived from the plural name when absent.
    #[serde(default)]
    pub key: Option<String>,
    /// Record number prefix, derived from the name when absent.
    #[serde(default)]
    pub number_prefix: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub color: Option<String>,
}

fn clean_key(raw: &str) -> AppResult<String> {
    let k = raw.trim().to_lowercase();
    let ok = k.len() >= 2
        && k.len() <= 40
        && k.starts_with(|c: char| c.is_ascii_lowercase())
        && k.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if !ok {
        return Err(invalid("key", "use 2–40 lower-case letters, digits or _, starting with a letter"));
    }
    if spec(&k).is_some() {
        return Err(invalid("key", "is reserved for a built-in record type"));
    }
    Ok(k)
}

fn clean_prefix(raw: &str) -> AppResult<String> {
    let p = raw.trim().to_uppercase();
    let ok = (1..=8).contains(&p.len())
        && p.starts_with(|c: char| c.is_ascii_uppercase())
        && p.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit());
    if ok {
        Ok(p)
    } else {
        Err(invalid("number_prefix", "use 1–8 capital letters or digits, starting with a letter"))
    }
}

/// "Purchase orders" → "PUR".
fn default_prefix(name: &str) -> String {
    let letters: String = name.chars().filter(char::is_ascii_alphabetic).take(3).collect::<String>().to_uppercase();
    if letters.is_empty() { "REC".into() } else { letters }
}

fn clean_icon(raw: Option<&str>) -> AppResult<Option<String>> {
    match raw {
        None => Ok(None),
        Some(i) if ICONS.contains(&i) => Ok(Some(i.to_owned())),
        Some(_) => Err(invalid("icon", "is not one of the available icons")),
    }
}

fn clean_color(raw: Option<&str>) -> AppResult<Option<String>> {
    match raw {
        None => Ok(None),
        Some(c) => {
            let c = c.trim().to_lowercase();
            if c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|x| x.is_ascii_hexdigit()) {
                Ok(Some(c))
            } else {
                Err(invalid("color", "must be a colour like #0f766e"))
            }
        }
    }
}

fn taken(e: sqlx::Error) -> AppError {
    if let sqlx::Error::Database(d) = &e {
        match d.constraint() {
            Some("custom_modules_key_uq") => return invalid("key", "is already used by another module"),
            Some("custom_modules_prefix_uq") => return invalid("number_prefix", "is already used by another module"),
            _ => {}
        }
    }
    e.into()
}

#[utoipa::path(post, path = "/api/v1/custom/modules", tag = "custom", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")), request_body = CreateModule,
    responses((status = 201, body = ModuleDetail), (status = 403), (status = 422)))]
pub async fn create(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Json(req): Json<CreateModule>,
) -> AppResult<(StatusCode, Json<ModuleDetail>)> {
    ctx.principal.require(&CUSTOM_MODULES_MANAGE)?;
    let name = clean_required("name", &req.name, 60)?;
    let plural = clean_required("plural_name", &req.plural_name, 60)?;
    let key = match req.key.as_deref().filter(|k| !k.trim().is_empty()) {
        Some(k) => clean_key(k)?,
        None => clean_key(&slug(&plural, 40)).map_err(|_| invalid("key", "could not be derived; choose one"))?,
    };
    let prefix =
        clean_prefix(req.number_prefix.as_deref().filter(|p| !p.trim().is_empty()).unwrap_or(&default_prefix(&name)))?;
    let description = clean_optional("description", req.description.as_deref().unwrap_or(""), 500)?;
    let icon = clean_icon(req.icon.as_deref())?.unwrap_or_else(|| "box".into());
    let color = clean_color(req.color.as_deref())?.unwrap_or_else(|| "#0f766e".into());
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM custom_modules WHERE deleted_at IS NULL")
        .fetch_one(ctx.tx.conn())
        .await?;
    if count >= MAX_MODULES {
        return Err(invalid("name", "a company can have at most 50 modules"));
    }
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO custom_modules (company_id, key, name, plural_name, description, icon, color, number_prefix, layout, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) RETURNING id",
    )
    .bind(ctx.company_id())
    .bind(&key)
    .bind(&name)
    .bind(&plural)
    .bind(&description)
    .bind(&icon)
    .bind(&color)
    .bind(&prefix)
    .bind(json!([{ "title": null, "columns": 2, "fields": [] }]))
    .bind(ctx.user.user_id)
    .fetch_one(ctx.tx.conn())
    .await
    .map_err(taken)?;
    ctx.audit(&meta, "custom.module.created", "custom_module", id, json!({ "key": key, "name": name })).await?;
    let m = load_module(&mut ctx, &id.to_string()).await?;
    let d = detail(&mut ctx, m).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(d)))
}

/// Check a layout against the module's active fields: known keys, each once.
pub fn clean_layout(raw: &Value, fields: &[Field]) -> AppResult<Value> {
    let sections: Vec<LayoutSection> =
        serde_json::from_value(raw.clone()).map_err(|_| invalid("layout", "must be a list of sections"))?;
    if sections.is_empty() || sections.len() > MAX_SECTIONS {
        return Err(invalid("layout", "use 1–20 sections"));
    }
    let mut seen = Vec::new();
    let mut out = Vec::new();
    for s in sections {
        let title = match s.title.as_deref() {
            Some(t) => clean_optional("layout", t, 60)?,
            None => None,
        };
        if !(1..=2).contains(&s.columns) {
            return Err(invalid("layout", "sections have 1 or 2 columns"));
        }
        for k in &s.fields {
            if !fields.iter().any(|f| &f.key == k && f.archived_at.is_none()) {
                return Err(invalid("layout", &format!("`{k}` is not a field of this module")));
            }
            if seen.contains(k) {
                return Err(invalid("layout", &format!("`{k}` appears twice")));
            }
            seen.push(k.clone());
        }
        out.push(LayoutSection { title, columns: s.columns, fields: s.fields });
    }
    Ok(serde_json::to_value(out).unwrap_or(Value::Array(vec![])))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateModule {
    pub version: i32,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub plural_name: Option<String>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<String>)]
    pub description: Option<Option<String>>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub number_prefix: Option<String>,
    /// A text-like, select, number or date field; `null` uses record numbers.
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<String>)]
    pub title_field_key: Option<Option<String>>,
    #[serde(default)]
    #[schema(value_type = Option<Vec<LayoutSection>>)]
    pub layout: Option<Value>,
    #[serde(default)]
    pub is_active: Option<bool>,
}

const TITLE_TYPES: [&str; 9] = ["text", "email", "phone", "url", "select", "number", "date", "formula", "currency"];

#[utoipa::path(patch, path = "/api/v1/custom/modules/{key}", tag = "custom", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("key" = String, Path, description = "Module key or id")),
    request_body = UpdateModule,
    responses((status = 200, body = ModuleDetail), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn update(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(key): Path<String>,
    Json(req): Json<UpdateModule>,
) -> AppResult<Json<ModuleDetail>> {
    ctx.principal.require(&CUSTOM_MODULES_MANAGE)?;
    let cur = load_module(&mut ctx, &key).await?;
    if cur.version != req.version {
        return Err(stale());
    }
    // A built-in record type keeps its name, numbering and title; only its
    // form layout is configurable.
    if cur.entity.is_some() {
        let other = req.name.is_some()
            || req.plural_name.is_some()
            || req.description.is_some()
            || req.icon.is_some()
            || req.color.is_some()
            || req.number_prefix.is_some()
            || req.title_field_key.is_some()
            || req.is_active.is_some();
        if other {
            return Err(invalid("module", "only the layout of a built-in record type can change"));
        }
    }
    let fields = load_fields(&mut ctx, cur.id, false).await?;
    let name = match &req.name {
        Some(n) => clean_required("name", n, 60)?,
        None => cur.name.clone(),
    };
    let plural = match &req.plural_name {
        Some(n) => clean_required("plural_name", n, 60)?,
        None => cur.plural_name.clone(),
    };
    let description = match &req.description {
        None => cur.description.clone(),
        Some(d) => clean_optional("description", d.as_deref().unwrap_or(""), 500)?,
    };
    let icon = clean_icon(req.icon.as_deref())?.unwrap_or_else(|| cur.icon.clone());
    let color = clean_color(req.color.as_deref())?.unwrap_or_else(|| cur.color.clone());
    let prefix = match &req.number_prefix {
        Some(p) => clean_prefix(p)?,
        None => cur.number_prefix.clone(),
    };
    let title_key = match &req.title_field_key {
        None => cur.title_field_key.clone(),
        Some(None) => None,
        Some(Some(k)) => {
            let ok = fields.iter().any(|f| &f.key == k && TITLE_TYPES.contains(&f.field_type.as_str()));
            if !ok {
                return Err(invalid("title_field_key", "must be an active text, choice, number or date field"));
            }
            Some(k.clone())
        }
    };
    let layout = match &req.layout {
        Some(l) => clean_layout(l, &fields)?,
        None => cur.layout.clone(),
    };
    let active = req.is_active.unwrap_or(cur.is_active);
    let n = sqlx::query(
        "UPDATE custom_modules SET name = $3, plural_name = $4, description = $5, icon = $6, color = $7,
                number_prefix = $8, title_field_key = $9, layout = $10, is_active = $11
          WHERE id = $1 AND version = $2",
    )
    .bind(cur.id)
    .bind(req.version)
    .bind(&name)
    .bind(&plural)
    .bind(&description)
    .bind(&icon)
    .bind(&color)
    .bind(&prefix)
    .bind(&title_key)
    .bind(&layout)
    .bind(active)
    .execute(ctx.tx.conn())
    .await
    .map_err(taken)?
    .rows_affected();
    if n == 0 {
        return Err(stale());
    }
    if title_key != cur.title_field_key {
        super::records::retitle_all(&mut ctx, cur.id).await?;
    }
    let mut changes = Map::new();
    diff(&mut changes, "name", json!(cur.name), json!(name));
    diff(&mut changes, "plural_name", json!(cur.plural_name), json!(plural));
    diff(&mut changes, "number_prefix", json!(cur.number_prefix), json!(prefix));
    diff(&mut changes, "title_field_key", json!(cur.title_field_key), json!(title_key));
    diff(&mut changes, "is_active", json!(cur.is_active), json!(active));
    if layout != cur.layout {
        changes.insert("layout".into(), json!("changed"));
    }
    ctx.audit(&meta, "custom.module.updated", "custom_module", cur.id, Value::Object(changes)).await?;
    let m = load_module(&mut ctx, &cur.id.to_string()).await?;
    let d = detail(&mut ctx, m).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

/// Delete a module with its records and views (records are soft-deleted and
/// keep their audit trail).
#[utoipa::path(delete, path = "/api/v1/custom/modules/{key}", tag = "custom", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("key" = String, Path, description = "Module key or id")),
    responses((status = 204), (status = 403), (status = 404), (status = 422)))]
pub async fn delete(mut ctx: CompanyCtx, meta: ClientMeta, Path(key): Path<String>) -> AppResult<StatusCode> {
    ctx.principal.require(&CUSTOM_MODULES_MANAGE)?;
    let m = load_module(&mut ctx, &key).await?;
    if m.entity.is_some() {
        return Err(invalid("module", "a built-in record type cannot be deleted"));
    }
    // Other modules may link here.
    let linked: Option<String> = sqlx::query_scalar(
        "SELECT mm.name || ' → ' || f.label FROM custom_fields f JOIN custom_modules mm ON mm.id = f.module_id
          WHERE f.field_type = 'relation' AND f.archived_at IS NULL AND mm.deleted_at IS NULL
            AND f.options->>'module_id' = $1::text AND f.module_id <> $1 LIMIT 1",
    )
    .bind(m.id)
    .fetch_optional(ctx.tx.conn())
    .await?;
    if let Some(l) = linked {
        return Err(invalid("module", &format!("is linked from {l}; archive that field first")));
    }
    sqlx::query("UPDATE custom_records SET deleted_at = now() WHERE module_id = $1 AND deleted_at IS NULL")
        .bind(m.id)
        .execute(ctx.tx.conn())
        .await?;
    sqlx::query("DELETE FROM custom_views WHERE module_id = $1").bind(m.id).execute(ctx.tx.conn()).await?;
    sqlx::query("UPDATE custom_modules SET deleted_at = now() WHERE id = $1").bind(m.id).execute(ctx.tx.conn()).await?;
    ctx.audit(
        &meta,
        "custom.module.deleted",
        "custom_module",
        m.id,
        json!({ "key": m.key, "records": m.record_count }),
    )
    .await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_prefixes() {
        assert_eq!(clean_key("Vendors").unwrap(), "vendors");
        assert!(clean_key("v").is_err());
        assert!(clean_key("1abc").is_err());
        assert!(clean_key("has-dash").is_err());
        assert_eq!(clean_prefix("ven").unwrap(), "VEN");
        assert!(clean_prefix("TOOLONGPREFIX").is_err());
        assert_eq!(default_prefix("Purchase order"), "PUR");
        assert_eq!(default_prefix("123"), "REC");
        assert!(clean_key("customer").is_err());
        assert!(clean_key("customers").is_ok());
    }
}
