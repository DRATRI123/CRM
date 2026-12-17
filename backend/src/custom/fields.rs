//! Fields of a module: add, change, reorder, archive, restore and delete.

use axum::{Json, extract::Path, http::StatusCode};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use utoipa::ToSchema;
use uuid::Uuid;

use super::{
    Choice, Condition, FIELD_TYPES, Field, FieldOptions, LayoutSection, Module, OPS, formula, is_numeric, load_fields,
    load_module,
    modules::{ModuleDetail, detail},
    records::Store,
    slug,
};
use crate::{
    auth::invalid,
    authz::catalog::CUSTOM_MODULES_MANAGE,
    company::{CompanyCtx, clean_optional, clean_required, nullable, stale},
    error::{AppError, AppResult},
    http::client::ClientMeta,
};

const MAX_FIELDS: usize = 100;
const MAX_CHOICES: usize = 100;
const NO_UNIQUE: [&str; 4] = ["boolean", "multi_select", "formula", "textarea"];

fn clean_choices(raw: &[Choice]) -> AppResult<Vec<Choice>> {
    if raw.is_empty() || raw.len() > MAX_CHOICES {
        return Err(invalid("options.choices", "add 1–100 choices"));
    }
    let mut out: Vec<Choice> = Vec::new();
    for c in raw {
        let label = clean_required("options.choices", &c.label, 60)?;
        let value = if c.value.trim().is_empty() { slug(&label, 40) } else { slug(&c.value, 40) };
        if out.iter().any(|x| x.value == value || x.label.eq_ignore_ascii_case(&label)) {
            return Err(invalid("options.choices", &format!("“{label}” is listed twice")));
        }
        let color = match c.color.as_deref() {
            None | Some("") => None,
            Some(col) => {
                let col = col.to_lowercase();
                if col.len() != 7 || !col.starts_with('#') || !col[1..].chars().all(|x| x.is_ascii_hexdigit()) {
                    return Err(invalid("options.choices", "colours look like #0f766e"));
                }
                Some(col)
            }
        };
        out.push(Choice { value, label, color });
    }
    Ok(out)
}

/// Does formula `key` (directly or through other formulas) use `target`?
fn uses(fields: &[Field], key: &str, target: &str, depth: usize) -> bool {
    if depth > MAX_FIELDS {
        return true;
    }
    let Some(f) = fields.iter().find(|f| f.key == key && f.field_type == "formula") else { return false };
    let Some(expr) = f.opts().formula.and_then(|s| formula::parse(&s).ok()) else { return false };
    let (nums, dates) = formula::references(&expr);
    nums.iter().chain(dates.iter()).any(|r| r == target || uses(fields, r, target, depth + 1))
}

/// Check type settings, keeping only the ones that apply to the type.
/// `fields` are the module's other active fields; `own_key` is the field's
/// key (for cycle and self-reference checks).
async fn clean_options(
    ctx: &mut CompanyCtx,
    module_id: Uuid,
    field_type: &str,
    raw: &Value,
    fields: &[Field],
    own_key: &str,
) -> AppResult<Value> {
    let o: FieldOptions = serde_json::from_value(if raw.is_null() { json!({}) } else { raw.clone() })
        .map_err(|e| invalid("options", &format!("are not valid: {e}")))?;
    let mut out = FieldOptions::default();
    match field_type {
        "select" | "multi_select" => out.choices = clean_choices(&o.choices)?,
        "text" | "textarea" => {
            let limit = if field_type == "text" { 500 } else { 10_000 };
            if let Some(m) = o.max_length {
                if m == 0 || m > limit {
                    return Err(invalid("options.max_length", &format!("must be 1–{limit}")));
                }
                out.max_length = Some(m);
            }
        }
        "number" | "currency" | "percent" | "formula" => {
            if field_type != "currency" {
                if let Some(d) = o.decimals
                    && d > 6
                {
                    return Err(invalid("options.decimals", "must be 0–6"));
                }
                out.decimals = Some(o.decimals.unwrap_or(if field_type == "number" { 0 } else { 2 }));
            }
            if field_type == "currency"
                && let Some(c) = o.currency.as_deref()
            {
                let c = c.trim().to_uppercase();
                if c.len() != 3 || !c.chars().all(|x| x.is_ascii_uppercase()) {
                    return Err(invalid("options.currency", "must be a 3-letter code like INR"));
                }
                out.currency = Some(c);
            }
            if field_type != "formula" {
                for (name, v) in [("options.min", o.min), ("options.max", o.max)] {
                    if let Some(x) = v
                        && (!x.is_finite() || x.abs() >= 1e13)
                    {
                        return Err(invalid(name, "is too large"));
                    }
                }
                if let (Some(a), Some(b)) = (o.min, o.max)
                    && a > b
                {
                    return Err(invalid("options.max", "must not be below the minimum"));
                }
                out.min = o.min;
                out.max = o.max;
            }
        }
        "relation" => match o.target.as_deref() {
            Some("customer") => out.target = Some("customer".into()),
            Some("module") => {
                let id = o.module_id.ok_or_else(|| invalid("options.module_id", "choose the module to link to"))?;
                let ok: bool = sqlx::query_scalar(
                    "SELECT EXISTS (SELECT 1 FROM custom_modules WHERE id = $1 AND deleted_at IS NULL AND entity IS NULL)",
                )
                .bind(id)
                .fetch_one(ctx.tx.conn())
                .await?;
                if !ok {
                    return Err(invalid("options.module_id", "is not a module of this company"));
                }
                out.target = Some("module".into());
                out.module_id = Some(id);
            }
            _ => return Err(invalid("options.target", "must be customer or module")),
        },
        _ => {}
    }
    if field_type == "formula" {
        let src = o.formula.as_deref().map(str::trim).unwrap_or("");
        if src.is_empty() {
            return Err(invalid("options.formula", "enter a formula"));
        }
        let expr = formula::parse(src).map_err(|e| invalid("options.formula", &e))?;
        let (nums, dates) = formula::references(&expr);
        for r in &nums {
            let f = fields.iter().find(|f| &f.key == r && f.key != own_key);
            match f {
                Some(f) if is_numeric(&f.field_type) => {}
                Some(f) => {
                    return Err(invalid(
                        "options.formula",
                        &format!(
                            "`{r}` is a {} field; only numbers can be calculated (use days() for dates)",
                            f.field_type
                        ),
                    ));
                }
                None => return Err(invalid("options.formula", &format!("`{r}` is not a field of this module"))),
            }
            if uses(fields, r, own_key, 0) {
                return Err(invalid("options.formula", &format!("`{r}` already uses this field, which would loop")));
            }
        }
        for r in &dates {
            if !fields
                .iter()
                .any(|f| &f.key == r && f.key != own_key && (f.field_type == "date" || f.field_type == "datetime"))
            {
                return Err(invalid("options.formula", &format!("days() needs date fields; `{r}` is not one")));
            }
        }
        out.formula = Some(src.to_owned());
    }
    if let Some(c) = o.visible_if {
        if c.field == own_key {
            return Err(invalid("options.visible_if", "a field cannot depend on itself"));
        }
        if !fields.iter().any(|f| f.key == c.field) {
            return Err(invalid("options.visible_if", "choose a field of this module"));
        }
        if !OPS.contains(&c.op.as_str()) {
            return Err(invalid("options.visible_if", "unknown comparison"));
        }
        out.visible_if = Some(Condition { field: c.field, op: c.op, value: c.value });
    }
    let _ = module_id;
    Ok(serde_json::to_value(out).unwrap_or_else(|_| json!({})))
}

/// Reject making a field unique while records share a value.
async fn ensure_unique_possible(ctx: &mut CompanyCtx, m: &Module, key: &str) -> AppResult<()> {
    let st = Store::of(m);
    let dup: Option<String> = sqlx::query_scalar(&format!(
        "SELECT lower({data}->>$2) FROM {table}
          WHERE {scope} AND deleted_at IS NULL AND {data} ? $2
          GROUP BY 1 HAVING count(*) > 1 LIMIT 1",
        data = st.data,
        table = st.table,
        scope = st.scope,
    ))
    .bind(m.id)
    .bind(key)
    .fetch_optional(ctx.tx.conn())
    .await?;
    match dup {
        Some(v) => Err(invalid("is_unique", &format!("several records already share “{v}”"))),
        None => Ok(()),
    }
}

async fn set_layout(ctx: &mut CompanyCtx, module_id: Uuid, layout: &[LayoutSection]) -> AppResult<()> {
    sqlx::query("UPDATE custom_modules SET layout = $2 WHERE id = $1")
        .bind(module_id)
        .bind(serde_json::to_value(layout).unwrap_or_else(|_| json!([])))
        .execute(ctx.tx.conn())
        .await?;
    Ok(())
}

fn sections(layout: &Value) -> Vec<LayoutSection> {
    serde_json::from_value(layout.clone()).unwrap_or_default()
}

fn append_to_layout(layout: &Value, key: &str) -> Vec<LayoutSection> {
    let mut s = sections(layout);
    if s.is_empty() {
        s.push(LayoutSection { title: None, columns: 2, fields: vec![] });
    }
    if !s.iter().any(|x| x.fields.iter().any(|k| k == key))
        && let Some(last) = s.last_mut()
    {
        last.fields.push(key.to_owned());
    }
    s
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateField {
    pub label: String,
    /// Derived from the label when absent; fixed once created.
    #[serde(default)]
    pub key: Option<String>,
    /// One of the 16 field types; fixed once created.
    pub field_type: String,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub is_unique: bool,
    #[serde(default)]
    pub help_text: Option<String>,
    #[serde(default)]
    #[schema(value_type = FieldOptions)]
    pub options: Value,
}

#[utoipa::path(post, path = "/api/v1/custom/modules/{key}/fields", tag = "custom", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("key" = String, Path, description = "Module key or id")),
    request_body = CreateField,
    responses((status = 201, body = ModuleDetail), (status = 403), (status = 404), (status = 422)))]
pub async fn create(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(key): Path<String>,
    Json(req): Json<CreateField>,
) -> AppResult<(StatusCode, Json<ModuleDetail>)> {
    ctx.principal.require(&CUSTOM_MODULES_MANAGE)?;
    let m = load_module(&mut ctx, &key).await?;
    let all = load_fields(&mut ctx, m.id, true).await?;
    let active: Vec<Field> = all.iter().filter(|f| f.archived_at.is_none()).cloned().collect();
    if active.len() >= MAX_FIELDS {
        return Err(invalid("label", "a module can have at most 100 fields"));
    }
    let label = clean_required("label", &req.label, 80)?;
    if !FIELD_TYPES.contains(&req.field_type.as_str()) {
        return Err(invalid("field_type", "is not a field type"));
    }
    let fkey = match req.key.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
        Some(k) => {
            let k = k.to_lowercase();
            if k.len() > 40
                || !k.starts_with(|c: char| c.is_ascii_lowercase())
                || !k.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
            {
                return Err(invalid("key", "use lower-case letters, digits or _, starting with a letter"));
            }
            if all.iter().any(|f| f.key == k) {
                return Err(invalid("key", "is already used in this module"));
            }
            k
        }
        None => {
            let base = slug(&label, 36);
            let mut k = base.clone();
            let mut n = 2;
            while all.iter().any(|f| f.key == k) {
                k = format!("{base}_{n}");
                n += 1;
            }
            k
        }
    };
    if super::BUILTIN_COLUMNS.contains(&fkey.as_str()) {
        return Err(invalid("key", "is reserved; choose another"));
    }
    let unique = req.is_unique && !NO_UNIQUE.contains(&req.field_type.as_str());
    let required = req.required && req.field_type != "formula";
    let help = clean_optional("help_text", req.help_text.as_deref().unwrap_or(""), 200)?;
    let options = clean_options(&mut ctx, m.id, &req.field_type, &req.options, &active, &fkey).await?;
    let position = active.iter().map(|f| f.position).max().unwrap_or(0) + 1;
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO custom_fields (company_id, module_id, key, label, field_type, required, is_unique, help_text, options, position)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) RETURNING id",
    )
    .bind(ctx.company_id())
    .bind(m.id)
    .bind(&fkey)
    .bind(&label)
    .bind(&req.field_type)
    .bind(required)
    .bind(unique)
    .bind(&help)
    .bind(&options)
    .bind(position)
    .fetch_one(ctx.tx.conn())
    .await?;
    set_layout(&mut ctx, m.id, &append_to_layout(&m.layout, &fkey)).await?;
    // A new field with a default title is the natural title.
    if m.entity.is_none()
        && m.title_field_key.is_none()
        && req.field_type == "text"
        && !active.iter().any(|f| f.field_type == "text")
    {
        sqlx::query("UPDATE custom_modules SET title_field_key = $2 WHERE id = $1")
            .bind(m.id)
            .bind(&fkey)
            .execute(ctx.tx.conn())
            .await?;
    }
    if req.field_type == "formula" {
        super::records::recompute_all(&mut ctx, m.id).await?;
    }
    ctx.audit(
        &meta,
        "custom.field.created",
        "custom_field",
        id,
        json!({ "module": m.key, "key": fkey, "type": req.field_type }),
    )
    .await?;
    let m = load_module(&mut ctx, &m.id.to_string()).await?;
    let d = detail(&mut ctx, m).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(d)))
}

async fn load_field(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<Field> {
    sqlx::query_as(
        "SELECT f.id, f.module_id, f.key, f.label, f.field_type, f.required, f.is_unique, f.help_text, f.options,
                f.position, f.archived_at, f.version
           FROM custom_fields f JOIN custom_modules m ON m.id = f.module_id
          WHERE f.id = $1 AND m.deleted_at IS NULL",
    )
    .bind(id)
    .fetch_optional(ctx.tx.conn())
    .await?
    .ok_or(AppError::NotFound)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateField {
    pub version: i32,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub required: Option<bool>,
    #[serde(default)]
    pub is_unique: Option<bool>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<String>)]
    pub help_text: Option<Option<String>>,
    /// Replaces the type settings. Removing a choice keeps it on records
    /// that have it until they are next edited.
    #[serde(default)]
    #[schema(value_type = Option<FieldOptions>)]
    pub options: Option<Value>,
}

#[utoipa::path(patch, path = "/api/v1/custom/fields/{id}", tag = "custom", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path, description = "Field id")),
    request_body = UpdateField,
    responses((status = 200, body = ModuleDetail), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn update(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<UpdateField>,
) -> AppResult<Json<ModuleDetail>> {
    ctx.principal.require(&CUSTOM_MODULES_MANAGE)?;
    let cur = load_field(&mut ctx, id).await?;
    if cur.version != req.version {
        return Err(stale());
    }
    let others: Vec<Field> =
        load_fields(&mut ctx, cur.module_id, false).await?.into_iter().filter(|f| f.id != cur.id).collect();
    let label = match &req.label {
        Some(l) => clean_required("label", l, 80)?,
        None => cur.label.clone(),
    };
    let required = req.required.unwrap_or(cur.required) && cur.field_type != "formula";
    let unique = req.is_unique.unwrap_or(cur.is_unique) && !NO_UNIQUE.contains(&cur.field_type.as_str());
    if unique && !cur.is_unique {
        let m = load_module(&mut ctx, &cur.module_id.to_string()).await?;
        ensure_unique_possible(&mut ctx, &m, &cur.key).await?;
    }
    let help = match &req.help_text {
        None => cur.help_text.clone(),
        Some(h) => clean_optional("help_text", h.as_deref().unwrap_or(""), 200)?,
    };
    let options = match &req.options {
        Some(o) => clean_options(&mut ctx, cur.module_id, &cur.field_type, o, &others, &cur.key).await?,
        None => cur.options.clone(),
    };
    let n = sqlx::query(
        "UPDATE custom_fields SET label = $3, required = $4, is_unique = $5, help_text = $6, options = $7
          WHERE id = $1 AND version = $2",
    )
    .bind(id)
    .bind(req.version)
    .bind(&label)
    .bind(required)
    .bind(unique)
    .bind(&help)
    .bind(&options)
    .execute(ctx.tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(stale());
    }
    let old = cur.opts();
    let new: FieldOptions = serde_json::from_value(options.clone()).unwrap_or_default();
    if old.formula != new.formula || old.decimals != new.decimals || old.visible_if != new.visible_if {
        super::records::recompute_all(&mut ctx, cur.module_id).await?;
    } else if old.choices != new.choices {
        super::records::retitle_all(&mut ctx, cur.module_id).await?;
    }
    let mut changes = Map::new();
    crate::company::diff(&mut changes, "label", json!(cur.label), json!(label));
    crate::company::diff(&mut changes, "required", json!(cur.required), json!(required));
    crate::company::diff(&mut changes, "is_unique", json!(cur.is_unique), json!(unique));
    if options != cur.options {
        changes.insert("options".into(), json!("changed"));
    }
    ctx.audit(&meta, "custom.field.updated", "custom_field", id, Value::Object(changes)).await?;
    let m = load_module(&mut ctx, &cur.module_id.to_string()).await?;
    let d = detail(&mut ctx, m).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

/// Archive (hide) a field. Its values stay on records and come back on restore.
#[utoipa::path(post, path = "/api/v1/custom/fields/{id}/archive", tag = "custom", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path, description = "Field id")),
    responses((status = 200, body = ModuleDetail), (status = 403), (status = 404), (status = 422)))]
pub async fn archive(mut ctx: CompanyCtx, meta: ClientMeta, Path(id): Path<Uuid>) -> AppResult<Json<ModuleDetail>> {
    ctx.principal.require(&CUSTOM_MODULES_MANAGE)?;
    let f = load_field(&mut ctx, id).await?;
    if f.archived_at.is_some() {
        return Err(invalid("field", "is already archived"));
    }
    let others: Vec<Field> =
        load_fields(&mut ctx, f.module_id, false).await?.into_iter().filter(|x| x.id != f.id).collect();
    for o in &others {
        let opts = o.opts();
        if let Some(src) = opts.formula.as_deref()
            && let Ok(expr) = formula::parse(src)
        {
            let (nums, dates) = formula::references(&expr);
            if nums.contains(&f.key) || dates.contains(&f.key) {
                return Err(invalid("field", &format!("is used in the formula of “{}”", o.label)));
            }
        }
        if opts.visible_if.as_ref().is_some_and(|c| c.field == f.key) {
            return Err(invalid("field", &format!("controls when “{}” is shown", o.label)));
        }
    }
    sqlx::query("UPDATE custom_fields SET archived_at = now(), required = false WHERE id = $1")
        .bind(id)
        .execute(ctx.tx.conn())
        .await?;
    let m = load_module(&mut ctx, &f.module_id.to_string()).await?;
    let mut layout = sections(&m.layout);
    for s in &mut layout {
        s.fields.retain(|k| k != &f.key);
    }
    set_layout(&mut ctx, m.id, &layout).await?;
    if m.title_field_key.as_deref() == Some(f.key.as_str()) {
        sqlx::query("UPDATE custom_modules SET title_field_key = NULL WHERE id = $1")
            .bind(m.id)
            .execute(ctx.tx.conn())
            .await?;
        super::records::retitle_all(&mut ctx, m.id).await?;
    }
    sqlx::query(
        "UPDATE custom_views SET config = jsonb_set(config, '{columns}',
                coalesce((SELECT jsonb_agg(c) FROM jsonb_array_elements(config->'columns') c WHERE c <> to_jsonb($2::text)), '[]'))
          WHERE module_id = $1 AND config ? 'columns'",
    )
    .bind(m.id)
    .bind(&f.key)
    .execute(ctx.tx.conn())
    .await?;
    ctx.audit(&meta, "custom.field.archived", "custom_field", id, json!({ "module": m.key, "key": f.key })).await?;
    let m = load_module(&mut ctx, &m.id.to_string()).await?;
    let d = detail(&mut ctx, m).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[utoipa::path(post, path = "/api/v1/custom/fields/{id}/restore", tag = "custom", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path, description = "Field id")),
    responses((status = 200, body = ModuleDetail), (status = 403), (status = 404), (status = 422)))]
pub async fn restore(mut ctx: CompanyCtx, meta: ClientMeta, Path(id): Path<Uuid>) -> AppResult<Json<ModuleDetail>> {
    ctx.principal.require(&CUSTOM_MODULES_MANAGE)?;
    let f = load_field(&mut ctx, id).await?;
    if f.archived_at.is_none() {
        return Err(invalid("field", "is not archived"));
    }
    let active = load_fields(&mut ctx, f.module_id, false).await?;
    if active.len() >= MAX_FIELDS {
        return Err(invalid("field", "a module can have at most 100 fields"));
    }
    // Its rules may point at fields archived since.
    let opts = f.opts();
    if let Some(c) = &opts.visible_if
        && !active.iter().any(|x| x.key == c.field)
    {
        return Err(invalid("field", "its visibility rule uses a field that is archived"));
    }
    if let Some(src) = opts.formula.as_deref()
        && let Ok(expr) = formula::parse(src)
    {
        let (nums, dates) = formula::references(&expr);
        if let Some(r) = nums.iter().chain(dates.iter()).find(|r| !active.iter().any(|x| &&x.key == r)) {
            return Err(invalid("field", &format!("its formula uses `{r}`, which is archived")));
        }
    }
    sqlx::query("UPDATE custom_fields SET archived_at = NULL WHERE id = $1").bind(id).execute(ctx.tx.conn()).await?;
    let m = load_module(&mut ctx, &f.module_id.to_string()).await?;
    set_layout(&mut ctx, m.id, &append_to_layout(&m.layout, &f.key)).await?;
    if f.field_type == "formula" || opts.visible_if.is_some() {
        super::records::recompute_all(&mut ctx, m.id).await?;
    }
    ctx.audit(&meta, "custom.field.restored", "custom_field", id, json!({ "module": m.key, "key": f.key })).await?;
    let m = load_module(&mut ctx, &m.id.to_string()).await?;
    let d = detail(&mut ctx, m).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

/// Delete an archived field and its values on every record.
#[utoipa::path(delete, path = "/api/v1/custom/fields/{id}", tag = "custom", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path, description = "Field id")),
    responses((status = 200, body = ModuleDetail), (status = 403), (status = 404), (status = 422)))]
pub async fn delete(mut ctx: CompanyCtx, meta: ClientMeta, Path(id): Path<Uuid>) -> AppResult<Json<ModuleDetail>> {
    ctx.principal.require(&CUSTOM_MODULES_MANAGE)?;
    let f = load_field(&mut ctx, id).await?;
    if f.archived_at.is_none() {
        return Err(invalid("field", "archive the field before deleting it"));
    }
    let m = load_module(&mut ctx, &f.module_id.to_string()).await?;
    let st = Store::of(&m);
    let n: i64 = sqlx::query_scalar(&format!(
        "WITH u AS (UPDATE {table} SET {data} = {data} - $2 WHERE {scope} AND {data} ? $2 RETURNING 1)
         SELECT count(*) FROM u",
        data = st.data,
        table = st.table,
        scope = st.scope,
    ))
    .bind(m.id)
    .bind(&f.key)
    .fetch_one(ctx.tx.conn())
    .await?;
    sqlx::query("DELETE FROM custom_fields WHERE id = $1").bind(id).execute(ctx.tx.conn()).await?;
    ctx.audit(&meta, "custom.field.deleted", "custom_field", id, json!({ "key": f.key, "values_removed": n })).await?;
    let d = detail(&mut ctx, m).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ReorderFields {
    /// Active field ids in the new order.
    pub ids: Vec<Uuid>,
}

#[utoipa::path(post, path = "/api/v1/custom/modules/{key}/fields/reorder", tag = "custom", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("key" = String, Path, description = "Module key or id")),
    request_body = ReorderFields,
    responses((status = 200, body = ModuleDetail), (status = 403), (status = 404), (status = 422)))]
pub async fn reorder(
    mut ctx: CompanyCtx,
    Path(key): Path<String>,
    Json(req): Json<ReorderFields>,
) -> AppResult<Json<ModuleDetail>> {
    ctx.principal.require(&CUSTOM_MODULES_MANAGE)?;
    let m = load_module(&mut ctx, &key).await?;
    let active = load_fields(&mut ctx, m.id, false).await?;
    let mut ids = req.ids.clone();
    ids.dedup();
    if ids.len() != active.len() || !active.iter().all(|f| ids.contains(&f.id)) {
        return Err(invalid("ids", "list every active field of the module once"));
    }
    sqlx::query(
        "UPDATE custom_fields f SET position = x.pos
           FROM unnest($2::uuid[]) WITH ORDINALITY AS x(id, pos)
          WHERE f.id = x.id AND f.module_id = $1 AND f.position <> x.pos",
    )
    .bind(m.id)
    .bind(&ids)
    .execute(ctx.tx.conn())
    .await?;
    let d = detail(&mut ctx, m).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_get_values_and_reject_duplicates() {
        let c = clean_choices(&[
            Choice { value: String::new(), label: "In stock".into(), color: Some("#0F766E".into()) },
            Choice { value: "out".into(), label: "Out of stock".into(), color: None },
        ])
        .unwrap();
        assert_eq!(c[0].value, "in_stock");
        assert_eq!(c[0].color.as_deref(), Some("#0f766e"));
        assert!(clean_choices(&[]).is_err());
        assert!(
            clean_choices(&[
                Choice { value: String::new(), label: "A".into(), color: None },
                Choice { value: String::new(), label: "a".into(), color: None },
            ])
            .is_err()
        );
    }

    #[test]
    fn layout_append_skips_existing() {
        let l = json!([{ "title": "Main", "columns": 2, "fields": ["a"] }]);
        let s = append_to_layout(&l, "b");
        assert_eq!(s[0].fields, vec!["a", "b"]);
        let s = append_to_layout(&serde_json::to_value(&s).unwrap(), "a");
        assert_eq!(s[0].fields, vec!["a", "b"]);
    }
}
