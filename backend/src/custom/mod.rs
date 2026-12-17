//! No-code modules (Phase 7a): administrators define modules with typed
//! fields and a form layout; people keep records in them. Values live in
//! `custom_records.data` (JSON) and are validated here against the module's
//! field definitions on every write, so the data stays as trustworthy as a
//! typed table: types, required and unique fields, choices, ranges, formula
//! results and links to other records are all enforced server-side.

pub mod entity;
pub mod fields;
pub mod formula;
pub mod modules;
pub mod records;
pub mod views;

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    authz::catalog::CUSTOM_MODULES_MANAGE,
    company::CompanyCtx,
    error::{AppError, AppResult},
};

pub const FIELD_TYPES: [&str; 16] = [
    "text",
    "textarea",
    "number",
    "currency",
    "percent",
    "date",
    "datetime",
    "boolean",
    "select",
    "multi_select",
    "email",
    "phone",
    "url",
    "user",
    "relation",
    "formula",
];
/// Columns every record has, usable in views, filters and sorting.
pub const BUILTIN_COLUMNS: [&str; 5] = ["number", "title", "owner", "created_at", "updated_at"];
pub const OPS: [&str; 11] =
    ["eq", "neq", "contains", "not_contains", "gt", "gte", "lt", "lte", "empty", "not_empty", "in"];
const NUMERIC: [&str; 4] = ["number", "currency", "percent", "formula"];
const MAX_ABS: f64 = 1e13;

pub fn is_numeric(field_type: &str) -> bool {
    NUMERIC.contains(&field_type)
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, PartialEq)]
pub struct Choice {
    /// Stable value stored in records.
    #[serde(default)]
    pub value: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

/// A comparison used by conditional fields, filters and formatting rules.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, PartialEq)]
pub struct Condition {
    pub field: String,
    /// `eq`, `neq`, `contains`, `not_contains`, `gt`, `gte`, `lt`, `lte`, `empty`, `not_empty` or `in`.
    pub op: String,
    #[serde(default)]
    pub value: Value,
}

/// Type settings of a field.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema, PartialEq)]
#[serde(default)]
pub struct FieldOptions {
    /// `select` and `multi_select`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<Choice>,
    /// Decimal places for `number`, `percent` and `formula` (0–6).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decimals: Option<u8>,
    /// 3-letter code for `currency` (the company's when absent).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    /// `text` (≤ 500) and `textarea` (≤ 10 000).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_length: Option<u32>,
    /// `formula`: see [`formula`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub formula: Option<String>,
    /// `relation`: `customer` or `module`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// `relation` with target `module`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub module_id: Option<Uuid>,
    /// Show the field only when this holds for the record being edited.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visible_if: Option<Condition>,
}

#[derive(Debug, Clone, Serialize, ToSchema, sqlx::FromRow)]
pub struct Field {
    pub id: Uuid,
    pub module_id: Uuid,
    pub key: String,
    pub label: String,
    pub field_type: String,
    pub required: bool,
    pub is_unique: bool,
    pub help_text: Option<String>,
    #[schema(value_type = FieldOptions)]
    pub options: Value,
    pub position: i32,
    pub archived_at: Option<DateTime<Utc>>,
    pub version: i32,
}

impl Field {
    pub fn opts(&self) -> FieldOptions {
        serde_json::from_value(self.options.clone()).unwrap_or_default()
    }
}

#[derive(Debug, Clone, Serialize, ToSchema, sqlx::FromRow)]
pub struct Module {
    pub id: Uuid,
    pub key: String,
    pub name: String,
    pub plural_name: String,
    pub description: Option<String>,
    pub icon: String,
    pub color: String,
    pub number_prefix: String,
    pub title_field_key: Option<String>,
    #[schema(value_type = Vec<LayoutSection>)]
    pub layout: Value,
    pub is_active: bool,
    /// Set on the hidden module that holds a built-in record type's custom
    /// fields: `lead`, `customer`, `opportunity` or `task`.
    pub entity: Option<String>,
    pub field_count: i64,
    pub record_count: i64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub version: i32,
}

/// One section of a module's form.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, PartialEq)]
pub struct LayoutSection {
    #[serde(default)]
    pub title: Option<String>,
    /// 1 or 2.
    #[serde(default = "two")]
    pub columns: u8,
    #[serde(default)]
    pub fields: Vec<String>,
}

fn two() -> u8 {
    2
}

pub const MODULE_SELECT: &str =
    "SELECT m.id, m.key, m.name, m.plural_name, m.description, m.icon, m.color, m.number_prefix,
        m.title_field_key, m.layout, m.is_active, m.entity,
        (SELECT count(*) FROM custom_fields f WHERE f.module_id = m.id AND f.archived_at IS NULL) AS field_count,
        (SELECT count(*) FROM custom_records r WHERE r.module_id = m.id AND r.deleted_at IS NULL) AS record_count,
        m.created_at, m.updated_at, m.version
   FROM custom_modules m";

pub fn can_manage(ctx: &CompanyCtx) -> bool {
    ctx.principal.decide(&CUSTOM_MODULES_MANAGE).is_allowed()
}

/// A live module by key or id. Inactive modules are visible to builders only.
pub async fn load_module(ctx: &mut CompanyCtx, key_or_id: &str) -> AppResult<Module> {
    let id = Uuid::parse_str(key_or_id).ok();
    let m: Option<Module> =
        sqlx::query_as(&format!("{MODULE_SELECT} WHERE m.deleted_at IS NULL AND ((m.key = $1) OR (m.id = $2))"))
            .bind(key_or_id)
            .bind(id)
            .fetch_optional(ctx.tx.conn())
            .await?;
    let m = match m {
        Some(m) => m,
        // Entity modules come into being when a builder first opens them.
        None if can_manage(ctx) && entity::spec(key_or_id).is_some() => {
            entity::ensure_module(ctx, key_or_id).await?;
            return Box::pin(load_module(ctx, key_or_id)).await;
        }
        None => return Err(AppError::NotFound),
    };
    if !m.is_active && !can_manage(ctx) {
        return Err(AppError::NotFound);
    }
    Ok(m)
}

/// A live user module (not the hidden module of a built-in record type).
pub async fn load_user_module(ctx: &mut CompanyCtx, key_or_id: &str) -> AppResult<Module> {
    let m = load_module(ctx, key_or_id).await?;
    if m.entity.is_some() {
        return Err(AppError::NotFound);
    }
    Ok(m)
}

pub async fn load_fields(ctx: &mut CompanyCtx, module_id: Uuid, include_archived: bool) -> AppResult<Vec<Field>> {
    Ok(sqlx::query_as(
        "SELECT id, module_id, key, label, field_type, required, is_unique, help_text, options, position, archived_at, version
           FROM custom_fields WHERE module_id = $1 AND ($2 OR archived_at IS NULL)
          ORDER BY position, created_at",
    )
    .bind(module_id)
    .bind(include_archived)
    .fetch_all(ctx.tx.conn())
    .await?)
}

/// `PREFIX-0001`.
pub fn record_key(prefix: &str, number: i32) -> String {
    format!("{prefix}-{number:04}")
}

// ---------------------------------------------------------------------------
// Values
// ---------------------------------------------------------------------------

pub fn is_empty(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => true,
        Some(Value::String(s)) => s.trim().is_empty(),
        Some(Value::Array(a)) => a.is_empty(),
        _ => false,
    }
}

fn as_number(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().replace(',', "").parse().ok(),
        _ => None,
    }
}

fn decimals_of(x: f64) -> usize {
    let s = format!("{x}");
    s.split_once('.').map_or(0, |(_, f)| f.len())
}

fn json_number(x: f64) -> Value {
    if x.fract() == 0.0 && x.abs() < 9.0e15 { json!(x as i64) } else { json!(x) }
}

/// Check and normalise one input value for a field (not formula, user,
/// relation existence or uniqueness, which need the database). `Ok(None)`
/// means "no value".
pub fn clean_value(f: &Field, o: &FieldOptions, raw: &Value) -> Result<Option<Value>, String> {
    if is_empty(Some(raw)) {
        return Ok(None);
    }
    let text = |max: usize| -> Result<String, String> {
        let Value::String(s) = raw else { return Err("must be text".into()) };
        let s = s.trim();
        if s.chars().count() > max {
            return Err(format!("must be at most {max} characters"));
        }
        Ok(s.to_owned())
    };
    let v = match f.field_type.as_str() {
        "text" => json!(text(o.max_length.map_or(500, |m| m.min(500) as usize))?),
        "textarea" => json!(text(o.max_length.map_or(10_000, |m| m.min(10_000) as usize))?),
        "number" | "currency" | "percent" => {
            let x = as_number(raw).ok_or("must be a number")?;
            if !x.is_finite() || x.abs() >= MAX_ABS {
                return Err("is too large".into());
            }
            let places = match f.field_type.as_str() {
                "currency" => 2,
                "percent" => usize::from(o.decimals.unwrap_or(2)),
                _ => usize::from(o.decimals.unwrap_or(2)),
            };
            if decimals_of(x) > places {
                return Err(if places == 0 {
                    "must be a whole number".into()
                } else {
                    format!("can have at most {places} decimal places")
                });
            }
            if let Some(min) = o.min
                && x < min
            {
                return Err(format!("must be at least {min}"));
            }
            if let Some(max) = o.max
                && x > max
            {
                return Err(format!("must be at most {max}"));
            }
            json_number(x)
        }
        "date" => {
            let s = text(10)?;
            NaiveDate::parse_from_str(&s, "%Y-%m-%d").map_err(|_| "must be a date (YYYY-MM-DD)")?;
            json!(s)
        }
        "datetime" => {
            let s = text(40)?;
            let d = DateTime::parse_from_rfc3339(&s).map_err(|_| "must be a date and time")?;
            json!(d.with_timezone(&Utc).to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
        }
        "boolean" => match raw {
            Value::Bool(b) => json!(b),
            _ => return Err("must be true or false".into()),
        },
        "select" => {
            let s = text(100)?;
            if !o.choices.iter().any(|c| c.value == s) {
                return Err("is not one of the choices".into());
            }
            json!(s)
        }
        "multi_select" => {
            let Value::Array(items) = raw else { return Err("must be a list of choices".into()) };
            let mut out: Vec<String> = Vec::new();
            for it in items {
                let Value::String(s) = it else { return Err("must be a list of choices".into()) };
                if !o.choices.iter().any(|c| &c.value == s) {
                    return Err(format!("“{s}” is not one of the choices"));
                }
                if !out.contains(s) {
                    out.push(s.clone());
                }
            }
            // Keep the defined order of choices.
            out.sort_by_key(|s| o.choices.iter().position(|c| &c.value == s));
            json!(out)
        }
        "email" => {
            let s = text(254)?;
            json!(crate::auth::normalize_email(&s).map_err(|_| "is not a valid email address")?)
        }
        "phone" => {
            let s = text(32)?;
            json!(crate::crm::clean_phone("x", &s).map_err(|_| "is not a valid phone number")?.unwrap_or_default())
        }
        "url" => {
            let s = text(500)?;
            let lower = s.to_lowercase();
            if !(lower.starts_with("https://") || lower.starts_with("http://"))
                || s.contains(char::is_whitespace)
                || s.len() < 10
            {
                return Err("must be a web address starting with https://".into());
            }
            json!(s)
        }
        "user" | "relation" => {
            let s = text(36)?;
            json!(Uuid::parse_str(&s).map_err(|_| "is not a valid reference")?.to_string())
        }
        "formula" => return Ok(None),
        _ => return Err("has an unknown type".into()),
    };
    Ok(Some(v))
}

/// Does `cond` hold for `data`? Mirrors `conditionHolds` in the frontend.
pub fn condition_holds(cond: &Condition, data: &Map<String, Value>) -> bool {
    compare(data.get(&cond.field), &cond.op, &cond.value)
}

pub fn compare(v: Option<&Value>, op: &str, target: &Value) -> bool {
    let empty = is_empty(v);
    match op {
        "empty" => return empty,
        "not_empty" => return !empty,
        _ => {}
    }
    let lower = |x: &Value| match x {
        Value::String(s) => Some(s.to_lowercase()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    };
    let eq = |a: &Value, b: &Value| match (as_number(a), as_number(b)) {
        (Some(x), Some(y)) if a.is_number() || b.is_number() => (x - y).abs() < 1e-9,
        _ => lower(a).is_some() && lower(a) == lower(b),
    };
    let Some(v) = v.filter(|_| !empty) else {
        return matches!(op, "neq" | "not_contains");
    };
    match op {
        "eq" => match v {
            Value::Array(items) => items.iter().any(|i| eq(i, target)),
            _ => eq(v, target),
        },
        "neq" => match v {
            Value::Array(items) => !items.iter().any(|i| eq(i, target)),
            _ => !eq(v, target),
        },
        "contains" | "not_contains" => {
            let hit = match v {
                Value::Array(items) => items.iter().any(|i| eq(i, target)),
                _ => match (lower(v), lower(target)) {
                    (Some(a), Some(b)) => a.contains(&b),
                    _ => false,
                },
            };
            (op == "contains") == hit
        }
        "in" => match target {
            Value::Array(opts) => opts.iter().any(|t| eq(v, t)),
            _ => false,
        },
        "gt" | "gte" | "lt" | "lte" => {
            let ord = match (as_number(v), as_number(target)) {
                (Some(a), Some(b)) if v.is_number() => a.partial_cmp(&b),
                _ => match (v, target) {
                    (Value::String(a), Value::String(b)) => Some(a.as_str().cmp(b.as_str())),
                    _ => None,
                },
            };
            let Some(ord) = ord else { return false };
            match op {
                "gt" => ord.is_gt(),
                "gte" => ord.is_ge(),
                "lt" => ord.is_lt(),
                _ => ord.is_le(),
            }
        }
        _ => false,
    }
}

/// Fill in formula results (in dependency order) and drop values of fields
/// hidden by their condition.
pub fn derive(fields: &[Field], data: &mut Map<String, Value>) {
    let formulas: Vec<(&Field, formula::Expr, u8)> = fields
        .iter()
        .filter(|f| f.field_type == "formula")
        .filter_map(|f| {
            let o = f.opts();
            Some((f, formula::parse(o.formula.as_deref()?).ok()?, o.decimals.unwrap_or(2)))
        })
        .collect();
    for (f, _, _) in &formulas {
        data.remove(&f.key);
    }
    // Each pass can resolve one more level of formulas that use formulas.
    for _ in 0..=formulas.len() {
        let mut changed = false;
        for (f, expr, places) in &formulas {
            let snapshot = &*data;
            let got = formula::eval(expr, &|k| {
                let field = fields.iter().find(|x| x.key == k)?;
                let v = snapshot.get(k)?;
                match field.field_type.as_str() {
                    "date" | "datetime" => {
                        let s = v.as_str()?;
                        NaiveDate::parse_from_str(s.get(..10)?, "%Y-%m-%d").ok().map(formula::Input::Date)
                    }
                    _ => as_number(v).map(formula::Input::Num),
                }
            })
            .map(|x| formula::round_to(x, i32::from(*places)))
            .filter(|x| x.abs() < MAX_ABS);
            let new = got.map(json_number);
            if data.get(&f.key) != new.as_ref() {
                match new {
                    Some(v) => data.insert(f.key.clone(), v),
                    None => data.remove(&f.key),
                };
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    hide(fields, data);
}

/// Remove values of fields whose `visible_if` does not hold.
fn hide(fields: &[Field], data: &mut Map<String, Value>) {
    for f in fields {
        if let Some(c) = f.opts().visible_if
            && !condition_holds(&c, data)
        {
            data.remove(&f.key);
        }
    }
}

/// Is the field shown for this record?
pub fn visible(f: &Field, data: &Map<String, Value>) -> bool {
    f.opts().visible_if.is_none_or(|c| condition_holds(&c, data))
}

/// The record's display name from its title field, else its key.
pub fn title_of(title_field: Option<&Field>, data: &Map<String, Value>, fallback: &str) -> String {
    let Some(f) = title_field else { return fallback.to_owned() };
    let Some(v) = data.get(&f.key).filter(|v| !is_empty(Some(v))) else { return fallback.to_owned() };
    let s = match (f.field_type.as_str(), v) {
        ("select", Value::String(s)) => {
            f.opts().choices.into_iter().find(|c| &c.value == s).map_or(s.clone(), |c| c.label)
        }
        (_, Value::String(s)) => s.clone(),
        (_, Value::Number(n)) => n.to_string(),
        (_, Value::Bool(b)) => b.to_string(),
        _ => return fallback.to_owned(),
    };
    let s: String = s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(300).collect();
    if s.is_empty() { fallback.to_owned() } else { s }
}

/// Turn "Purchase orders" into `purchase_orders`.
pub fn slug(s: &str, max: usize) -> String {
    let mut out = String::new();
    for c in s.trim().to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('_') && !out.is_empty() {
            out.push('_');
        }
    }
    let mut out: String = out.trim_matches('_').chars().take(max).collect();
    out = out.trim_end_matches('_').to_owned();
    if !out.starts_with(|c: char| c.is_ascii_lowercase()) {
        out = format!("f_{out}").chars().take(max).collect();
    }
    out
}

pub fn validation(errors: Map<String, Value>) -> AppError {
    AppError::Validation(Value::Object(errors))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(key: &str, t: &str, options: Value) -> Field {
        Field {
            id: Uuid::nil(),
            module_id: Uuid::nil(),
            key: key.into(),
            label: key.into(),
            field_type: t.into(),
            required: false,
            is_unique: false,
            help_text: None,
            options,
            position: 0,
            archived_at: None,
            version: 1,
        }
    }

    #[test]
    fn values_are_checked_and_normalised() {
        let num = field("n", "number", json!({ "decimals": 0, "min": 1, "max": 10 }));
        let o = num.opts();
        assert_eq!(clean_value(&num, &o, &json!("7")).unwrap(), Some(json!(7)));
        assert!(clean_value(&num, &o, &json!(7.5)).is_err());
        assert!(clean_value(&num, &o, &json!(11)).is_err());
        assert_eq!(clean_value(&num, &o, &json!("")).unwrap(), None);
        let cur = field("c", "currency", json!({}));
        assert_eq!(clean_value(&cur, &cur.opts(), &json!("1,250.50")).unwrap(), Some(json!(1250.5)));
        assert!(clean_value(&cur, &cur.opts(), &json!(1.005)).is_err());
        let sel = field(
            "s",
            "multi_select",
            json!({ "choices": [{ "value": "a", "label": "A" }, { "value": "b", "label": "B" }] }),
        );
        assert_eq!(clean_value(&sel, &sel.opts(), &json!(["b", "a", "b"])).unwrap(), Some(json!(["a", "b"])));
        assert!(clean_value(&sel, &sel.opts(), &json!(["z"])).is_err());
        let url = field("u", "url", json!({}));
        assert!(clean_value(&url, &url.opts(), &json!("javascript:alert(1)")).is_err());
        assert!(clean_value(&url, &url.opts(), &json!("https://example.in/x")).is_ok());
        let dt = field("d", "datetime", json!({}));
        assert_eq!(
            clean_value(&dt, &dt.opts(), &json!("2026-12-17T10:30:00+05:30")).unwrap(),
            Some(json!("2026-12-17T05:00:00Z"))
        );
        let d = field("d", "date", json!({}));
        assert!(clean_value(&d, &d.opts(), &json!("2026-02-30")).is_err());
        let e = field("e", "email", json!({}));
        assert_eq!(clean_value(&e, &e.opts(), &json!(" A@B.IN ")).unwrap(), Some(json!("a@b.in")));
    }

    #[test]
    fn comparisons() {
        assert!(compare(Some(&json!("Gold")), "eq", &json!("gold")));
        assert!(compare(Some(&json!(5)), "gt", &json!("4")));
        assert!(compare(Some(&json!("2026-12-01")), "lt", &json!("2026-12-17")));
        assert!(compare(Some(&json!(["a", "b"])), "contains", &json!("b")));
        assert!(compare(None, "empty", &Value::Null));
        assert!(compare(None, "neq", &json!("x")));
        assert!(!compare(None, "eq", &json!("x")));
        assert!(compare(Some(&json!("b")), "in", &json!(["a", "b"])));
        assert!(compare(Some(&json!("Ayurveda clinic")), "contains", &json!("CLINIC")));
    }

    #[test]
    fn formulas_and_visibility_are_derived() {
        let fields = vec![
            field("qty", "number", json!({})),
            field("price", "currency", json!({})),
            field("total", "formula", json!({ "formula": "qty * price", "decimals": 2 })),
            field("with_tax", "formula", json!({ "formula": "total * 1.18", "decimals": 2 })),
            field("kind", "select", json!({ "choices": [{ "value": "b2b", "label": "B2B" }] })),
            field("gstin", "text", json!({ "visible_if": { "field": "kind", "op": "eq", "value": "b2b" } })),
        ];
        let mut data = Map::new();
        data.insert("qty".into(), json!(3));
        data.insert("price".into(), json!(100.5));
        data.insert("gstin".into(), json!("24AAA"));
        derive(&fields, &mut data);
        assert_eq!(data["total"], json!(301.5));
        assert_eq!(data["with_tax"], json!(355.77));
        assert!(!data.contains_key("gstin"), "hidden fields lose their value");
        data.insert("kind".into(), json!("b2b"));
        data.insert("gstin".into(), json!("24AAA"));
        derive(&fields, &mut data);
        assert_eq!(data["gstin"], json!("24AAA"));
    }

    #[test]
    fn titles_and_slugs() {
        let sel = field("tier", "select", json!({ "choices": [{ "value": "gold", "label": "Gold tier" }] }));
        let mut data = Map::new();
        data.insert("tier".into(), json!("gold"));
        assert_eq!(title_of(Some(&sel), &data, "V-0001"), "Gold tier");
        assert_eq!(title_of(None, &data, "V-0001"), "V-0001");
        assert_eq!(slug("Purchase Orders!", 40), "purchase_orders");
        assert_eq!(slug("2026 plan", 40), "f_2026_plan");
        assert_eq!(record_key("VEN", 7), "VEN-0007");
    }
}
