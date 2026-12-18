//! Records of a module: list with search, filters and sorting; create, read,
//! edit and delete with every value checked against the module's fields.

use std::collections::{HashMap, HashSet};

use axum::{
    Json,
    extract::{Path, Query},
    http::StatusCode,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sqlx::{Postgres, QueryBuilder};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::{
    BUILTIN_COLUMNS, Condition, Field, Module, OPS, clean_value, derive, is_empty, is_numeric, load_fields,
    load_module, load_user_module,
    modules::{ModuleDetail, detail},
    title_of, validation, visible,
};
use crate::{
    auth::invalid,
    authz::{
        RecordAttrs,
        catalog::{CUSTOM_RECORDS_CREATE, CUSTOM_RECORDS_DELETE, CUSTOM_RECORDS_EDIT, CUSTOM_RECORDS_VIEW},
    },
    company::{CompanyCtx, nullable, stale},
    crm::{like_pattern, owner_placement, paging},
    error::{AppError, AppResult},
    http::client::ClientMeta,
};

const MAX_FILTERS: usize = 20;

#[derive(Debug, Clone, Serialize, ToSchema, sqlx::FromRow)]
pub struct Record {
    pub id: Uuid,
    pub module_id: Uuid,
    pub number: i32,
    /// `PREFIX-0001`.
    pub key: String,
    pub title: String,
    /// Values by field key; formulas are included, hidden fields are not.
    #[schema(value_type = Object)]
    pub data: Value,
    pub owner_user_id: Option<Uuid>,
    pub owner_name: Option<String>,
    pub branch_id: Option<Uuid>,
    pub department_id: Option<Uuid>,
    pub created_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub version: i32,
    #[sqlx(skip)]
    pub can_edit: bool,
    #[sqlx(skip)]
    pub can_delete: bool,
}

const SELECT: &str = "SELECT r.id, r.module_id, r.number,
        m.number_prefix || '-' || CASE WHEN r.number < 10000 THEN lpad(r.number::text, 4, '0') ELSE r.number::text END AS key,
        r.title, r.data, r.owner_user_id, coalesce(u.display_name, u.full_name) AS owner_name, r.branch_id,
        r.department_id, r.created_by, r.created_at, r.updated_at, r.version
   FROM custom_records r
   JOIN custom_modules m ON m.id = r.module_id
   LEFT JOIN users u ON u.id = r.owner_user_id";

fn attrs(r: &Record) -> RecordAttrs {
    RecordAttrs { owner_user_id: r.owner_user_id, branch_id: r.branch_id, department_id: r.department_id }
}

fn mine(ctx: &CompanyCtx, r: &Record) -> bool {
    r.created_by == Some(ctx.user.user_id)
}

fn annotate(ctx: &CompanyCtx, r: &mut Record) {
    let a = attrs(r);
    let edit = ctx.principal.decide(&CUSTOM_RECORDS_EDIT);
    r.can_edit = edit.permits(&ctx.principal, &a) || (mine(ctx, r) && edit.is_allowed());
    r.can_delete = ctx.principal.decide(&CUSTOM_RECORDS_DELETE).permits(&ctx.principal, &a);
}

/// A live record the caller may see (404 otherwise), annotated.
async fn load(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<Record> {
    let mut r: Record =
        sqlx::query_as(&format!("{SELECT} WHERE r.id = $1 AND r.deleted_at IS NULL AND m.deleted_at IS NULL"))
            .bind(id)
            .fetch_optional(ctx.tx.conn())
            .await?
            .ok_or(AppError::NotFound)?;
    let view = ctx.principal.decide(&CUSTOM_RECORDS_VIEW);
    if !(view.is_allowed() && (view.permits(&ctx.principal, &attrs(&r)) || mine(ctx, &r))) {
        return Err(AppError::NotFound);
    }
    annotate(ctx, &mut r);
    Ok(r)
}

// ---------------------------------------------------------------------------
// Display labels of linked users, customers and records
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct RefLabel {
    /// `user`, `customer` or `record`.
    pub kind: String,
    pub label: String,
    /// Record key, for records.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sub: Option<String>,
    /// Module key, for records.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub module_key: Option<String>,
}

pub(crate) async fn refs_for(
    ctx: &mut CompanyCtx,
    fields: &[Field],
    records: &[&Value],
) -> AppResult<HashMap<Uuid, RefLabel>> {
    let (mut users, mut customers, mut recs) = (HashSet::new(), HashSet::new(), HashSet::new());
    for f in fields {
        let set = match (f.field_type.as_str(), f.opts().target.as_deref()) {
            ("user", _) => &mut users,
            ("relation", Some("customer")) => &mut customers,
            ("relation", _) => &mut recs,
            _ => continue,
        };
        for d in records {
            if let Some(id) = d.get(&f.key).and_then(Value::as_str).and_then(|s| Uuid::parse_str(s).ok()) {
                set.insert(id);
            }
        }
    }
    let mut out = HashMap::new();
    if !users.is_empty() {
        let rows: Vec<(Uuid, String)> = sqlx::query_as(
            "SELECT u.id, coalesce(u.display_name, u.full_name) FROM users u
               JOIN company_memberships cm ON cm.user_id = u.id WHERE u.id = ANY($1)",
        )
        .bind(users.into_iter().collect::<Vec<_>>())
        .fetch_all(ctx.tx.conn())
        .await?;
        for (id, label) in rows {
            out.insert(id, RefLabel { kind: "user".into(), label, sub: None, module_key: None });
        }
    }
    if !customers.is_empty() {
        let rows: Vec<(Uuid, String)> =
            sqlx::query_as("SELECT id, display_name FROM customers WHERE id = ANY($1) AND deleted_at IS NULL")
                .bind(customers.into_iter().collect::<Vec<_>>())
                .fetch_all(ctx.tx.conn())
                .await?;
        for (id, label) in rows {
            out.insert(id, RefLabel { kind: "customer".into(), label, sub: None, module_key: None });
        }
    }
    if !recs.is_empty() {
        let rows: Vec<(Uuid, String, String, String)> = sqlx::query_as(
            "SELECT r.id, r.title,
                    m.number_prefix || '-' || CASE WHEN r.number < 10000 THEN lpad(r.number::text, 4, '0') ELSE r.number::text END,
                    m.key
               FROM custom_records r JOIN custom_modules m ON m.id = r.module_id
              WHERE r.id = ANY($1) AND r.deleted_at IS NULL AND m.deleted_at IS NULL",
        )
        .bind(recs.into_iter().collect::<Vec<_>>())
        .fetch_all(ctx.tx.conn())
        .await?;
        for (id, label, key, module_key) in rows {
            out.insert(id, RefLabel { kind: "record".into(), label, sub: Some(key), module_key: Some(module_key) });
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Listing
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize, IntoParams)]
pub struct RecordQuery {
    /// Search in the title, number and text values.
    pub q: Option<String>,
    /// JSON list of `{ field, op, value }` (all must hold).
    pub filters: Option<String>,
    /// A field key or `number`, `title`, `owner`, `created_at`, `updated_at`.
    pub sort: Option<String>,
    /// `asc` or `desc`.
    pub dir: Option<String>,
    pub owner: Option<Uuid>,
    pub page: Option<i64>,
    pub per_page: Option<i64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RecordPage {
    pub data: Vec<Record>,
    pub total: i64,
    pub page: i64,
    pub per_page: i64,
    /// Labels of linked users, customers and records, by id.
    pub refs: HashMap<Uuid, RefLabel>,
    pub can_create: bool,
}

/// The SQL value of a column for filtering and sorting, and whether it is numeric.
fn column(fields: &[Field], key: &str) -> Option<(String, Kind)> {
    Some(match key {
        "number" => ("r.number::numeric".into(), Kind::Num),
        "title" => ("r.title".into(), Kind::Text),
        "owner" => ("r.owner_user_id::text".into(), Kind::Text),
        "created_at" => {
            ("to_char(r.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')".into(), Kind::Text)
        }
        "updated_at" => {
            ("to_char(r.updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')".into(), Kind::Text)
        }
        _ => return field_column(fields, key, "r.data"),
    })
}

/// The SQL value of a custom field inside the JSON column `data`.
fn field_column(fields: &[Field], key: &str, data: &str) -> Option<(String, Kind)> {
    let f = fields.iter().find(|f| f.key == key)?;
    // Keys match ^[a-z][a-z0-9_]*$ (checked by the database), so they are
    // safe inside a quoted literal; `data` is one of our column names.
    Some(if is_numeric(&f.field_type) {
        (format!("({data}->>'{key}')::numeric"), Kind::Num)
    } else if f.field_type == "multi_select" {
        (format!("({data}->'{key}')"), Kind::List)
    } else {
        (format!("({data}->>'{key}')"), Kind::Text)
    })
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Num,
    Text,
    List,
}

fn as_text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn as_num(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// Add ` AND (…)` for one filter. `Err` names what is wrong.
fn push_filter(qb: &mut QueryBuilder<'_, Postgres>, fields: &[Field], c: &Condition) -> Result<(), String> {
    let col = column(fields, &c.field).ok_or_else(|| format!("`{}` is not a column of this module", c.field))?;
    push_condition(qb, col, c)
}

/// Add ` AND (…)` for a filter on a custom field kept in the JSON column `data`.
pub(crate) fn push_field_filter(
    qb: &mut QueryBuilder<'_, Postgres>,
    fields: &[Field],
    data: &str,
    c: &Condition,
) -> Result<(), String> {
    let col = field_column(fields, &c.field, data).ok_or_else(|| format!("`{}` is not a custom field", c.field))?;
    push_condition(qb, col, c)
}

fn push_condition(
    qb: &mut QueryBuilder<'_, Postgres>,
    (col, kind): (String, Kind),
    c: &Condition,
) -> Result<(), String> {
    if !OPS.contains(&c.op.as_str()) {
        return Err(format!("`{}` is not a comparison", c.op));
    }
    qb.push(" AND (");
    match (c.op.as_str(), kind) {
        ("empty", Kind::List) => qb.push(format!("coalesce(jsonb_array_length({col}), 0) = 0")),
        ("not_empty", Kind::List) => qb.push(format!("coalesce(jsonb_array_length({col}), 0) > 0")),
        ("empty", _) => qb.push(format!("{col} IS NULL")),
        ("not_empty", _) => qb.push(format!("{col} IS NOT NULL")),
        ("in", Kind::List) | ("in", _) => {
            let Value::Array(items) = &c.value else { return Err("`in` needs a list".into()) };
            let vals: Vec<String> = items.iter().filter_map(as_text).map(|s| s.to_lowercase()).collect();
            if kind == Kind::List {
                qb.push(format!("{col} ?| ")).push_bind(vals)
            } else if kind == Kind::Num {
                let nums: Vec<f64> = items.iter().filter_map(as_num).collect();
                qb.push(format!("{col} = ANY(")).push_bind(nums).push("::numeric[])")
            } else {
                qb.push(format!("lower({col}) = ANY(")).push_bind(vals).push(")")
            }
        }
        (op @ ("eq" | "neq" | "contains" | "not_contains"), Kind::List) => {
            let v = as_text(&c.value).ok_or("needs a value")?;
            let neg = op == "neq" || op == "not_contains";
            qb.push(if neg { "NOT " } else { "" }).push(format!("coalesce({col} ? ")).push_bind(v).push(", false)")
        }
        (op @ ("eq" | "neq"), Kind::Num) => {
            let v = as_num(&c.value).ok_or("needs a number")?;
            if op == "eq" {
                qb.push(format!("{col} = ")).push_bind(v).push("::numeric")
            } else {
                qb.push(format!("{col} IS NULL OR {col} <> ")).push_bind(v).push("::numeric")
            }
        }
        (op @ ("eq" | "neq"), Kind::Text) => {
            let v = as_text(&c.value).ok_or("needs a value")?.to_lowercase();
            if op == "eq" {
                qb.push(format!("lower({col}) = ")).push_bind(v)
            } else {
                qb.push(format!("{col} IS NULL OR lower({col}) <> ")).push_bind(v)
            }
        }
        (op @ ("contains" | "not_contains"), _) => {
            let v = as_text(&c.value).ok_or("needs a value")?;
            let pattern = like_pattern(Some(&v)).ok_or("needs a value")?;
            let text = if kind == Kind::Num { format!("{col}::text") } else { col.clone() };
            if op == "contains" {
                qb.push(format!("{text} ILIKE ")).push_bind(pattern)
            } else {
                qb.push(format!("{text} IS NULL OR {text} NOT ILIKE ")).push_bind(pattern)
            }
        }
        (op, k) => {
            let sym = match op {
                "gt" => ">",
                "gte" => ">=",
                "lt" => "<",
                _ => "<=",
            };
            if k == Kind::Num {
                let v = as_num(&c.value).ok_or("needs a number")?;
                qb.push(format!("{col} {sym} ")).push_bind(v).push("::numeric")
            } else if k == Kind::Text {
                let v = as_text(&c.value).ok_or("needs a value")?;
                qb.push(format!("{col} {sym} ")).push_bind(v)
            } else {
                return Err("lists cannot be compared".into());
            }
        }
    };
    qb.push(")");
    Ok(())
}

pub fn parse_filters(raw: Option<&str>) -> AppResult<Vec<Condition>> {
    let Some(raw) = raw.filter(|s| !s.trim().is_empty()) else { return Ok(vec![]) };
    let list: Vec<Condition> = serde_json::from_str(raw).map_err(|_| invalid("filters", "must be a JSON list"))?;
    if list.len() > MAX_FILTERS {
        return Err(invalid("filters", "use at most 20 filters"));
    }
    Ok(list)
}

/// Check filters against the module's columns (for saved views too).
pub fn check_filters(fields: &[Field], list: &[Condition]) -> Result<(), String> {
    let mut qb = QueryBuilder::<Postgres>::new("");
    for c in list {
        push_filter(&mut qb, fields, c)?;
    }
    Ok(())
}

pub fn is_column(fields: &[Field], key: &str) -> bool {
    BUILTIN_COLUMNS.contains(&key) || fields.iter().any(|f| f.key == key)
}

#[allow(clippy::too_many_arguments)]
fn push_where(
    qb: &mut QueryBuilder<'_, Postgres>,
    module_id: Uuid,
    filter: &Value,
    me: Uuid,
    fields: &[Field],
    pattern: Option<&String>,
    owner: Option<Uuid>,
    conds: &[Condition],
) -> Result<(), String> {
    qb.push(" WHERE r.deleted_at IS NULL AND r.module_id = ").push_bind(module_id);
    qb.push(" AND (app_scope_permits(")
        .push_bind(filter.clone())
        .push(", r.owner_user_id, r.branch_id, r.department_id) OR r.created_by = ")
        .push_bind(me)
        .push(")");
    if let Some(p) = pattern {
        qb.push(" AND (r.title ILIKE ")
            .push_bind(p.clone())
            .push(" OR (m.number_prefix || '-' || lpad(r.number::text, 4, '0')) ILIKE ")
            .push_bind(p.clone())
            .push(" OR EXISTS (SELECT 1 FROM jsonb_each_text(r.data) kv WHERE kv.value ILIKE ")
            .push_bind(p.clone())
            .push("))");
    }
    if let Some(o) = owner {
        qb.push(" AND r.owner_user_id = ").push_bind(o);
    }
    for c in conds {
        push_filter(qb, fields, c)?;
    }
    Ok(())
}

#[utoipa::path(get, path = "/api/v1/custom/modules/{key}/records", tag = "custom", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("key" = String, Path, description = "Module key or id"), RecordQuery),
    responses((status = 200, body = RecordPage), (status = 403), (status = 404), (status = 422)))]
pub async fn list(
    mut ctx: CompanyCtx,
    Path(key): Path<String>,
    Query(q): Query<RecordQuery>,
) -> AppResult<Json<RecordPage>> {
    ctx.principal.require(&CUSTOM_RECORDS_VIEW)?;
    let m = load_user_module(&mut ctx, &key).await?;
    let fields = load_fields(&mut ctx, m.id, false).await?;
    let conds = parse_filters(q.filters.as_deref())?;
    let sort = q.sort.as_deref().unwrap_or("number");
    let (sort_col, _) = column(&fields, sort).ok_or_else(|| invalid("sort", "is not a column of this module"))?;
    let dir = match q.dir.as_deref().unwrap_or("desc") {
        "asc" => "ASC",
        "desc" => "DESC",
        _ => return Err(invalid("dir", "must be asc or desc")),
    };
    let sort_col = if sort_col.starts_with("(r.data->>") && !sort_col.ends_with("numeric") {
        format!("lower({sort_col})")
    } else {
        sort_col
    };
    let (page, per_page, offset) = paging(q.page, q.per_page);
    let filter = ctx.principal.decide(&CUSTOM_RECORDS_VIEW).scope_filter(&ctx.principal);
    let me = ctx.user.user_id;
    let pattern = like_pattern(q.q.as_deref());

    let mut count = QueryBuilder::<Postgres>::new(
        "SELECT count(*) FROM custom_records r JOIN custom_modules m ON m.id = r.module_id",
    );
    push_where(&mut count, m.id, &filter, me, &fields, pattern.as_ref(), q.owner, &conds)
        .map_err(|e| invalid("filters", &e))?;
    let total: i64 = count.build_query_scalar().fetch_one(ctx.tx.conn()).await?;

    let mut qb = QueryBuilder::<Postgres>::new(SELECT);
    push_where(&mut qb, m.id, &filter, me, &fields, pattern.as_ref(), q.owner, &conds)
        .map_err(|e| invalid("filters", &e))?;
    qb.push(format!(" ORDER BY {sort_col} {dir} NULLS LAST, r.number DESC LIMIT "))
        .push_bind(per_page)
        .push(" OFFSET ")
        .push_bind(offset);
    let mut data: Vec<Record> = qb.build_query_as().fetch_all(ctx.tx.conn()).await?;
    for r in &mut data {
        annotate(&ctx, r);
    }
    let refs = refs_for(&mut ctx, &fields, &data.iter().map(|r| &r.data).collect::<Vec<_>>()).await?;
    let can_create = m.is_active && ctx.principal.decide(&CUSTOM_RECORDS_CREATE).is_allowed();
    ctx.commit().await?;
    Ok(Json(RecordPage { data, total, page, per_page, refs, can_create }))
}

// ---------------------------------------------------------------------------
// Writing values
// ---------------------------------------------------------------------------

/// Apply `patch` to `data`: check each value, compute formulas, drop hidden
/// values, then check required fields, links and unique values. Errors are
/// keyed `data.<field key>`.
pub(crate) async fn build_data(
    ctx: &mut CompanyCtx,
    m: &Module,
    fields: &[Field],
    mut data: Map<String, Value>,
    patch: &Map<String, Value>,
    self_id: Option<Uuid>,
) -> AppResult<Map<String, Value>> {
    let st = Store::of(m);
    let prefix = st.error_prefix;
    let mut errors = Map::new();
    for (k, raw) in patch {
        let Some(f) = fields.iter().find(|f| &f.key == k) else {
            errors.insert(format!("{prefix}.{k}"), json!("is not a field of this module"));
            continue;
        };
        if f.field_type == "formula" {
            continue;
        }
        match clean_value(f, &f.opts(), raw) {
            Ok(Some(v)) => {
                data.insert(k.clone(), v);
            }
            Ok(None) => {
                data.remove(k);
            }
            Err(e) => {
                errors.insert(format!("{prefix}.{k}"), json!(e));
            }
        }
    }
    derive(fields, &mut data);
    for f in fields.iter().filter(|f| f.required && visible(f, &data)) {
        let v = data.get(&f.key);
        if f.field_type == "boolean" {
            if v != Some(&Value::Bool(true)) {
                errors.entry(format!("{prefix}.{}", f.key)).or_insert(json!("must be ticked"));
            }
        } else if is_empty(v) {
            errors.entry(format!("{prefix}.{}", f.key)).or_insert(json!("is required"));
        }
    }
    // Links must point at something that exists in this company.
    for f in fields.iter().filter(|f| f.field_type == "user" || f.field_type == "relation") {
        if errors.contains_key(&format!("{prefix}.{}", f.key)) {
            continue;
        }
        let Some(id) = data.get(&f.key).and_then(Value::as_str).and_then(|s| Uuid::parse_str(s).ok()) else { continue };
        // Unchanged links stay valid even if the target was archived since.
        if !patch.contains_key(&f.key) {
            continue;
        }
        let o = f.opts();
        let ok: bool = match (f.field_type.as_str(), o.target.as_deref()) {
            ("user", _) => {
                sqlx::query_scalar(
                    "SELECT EXISTS (SELECT 1 FROM company_memberships WHERE user_id = $1 AND status = 'active' AND company_id = app_current_company())",
                )
                .bind(id)
                .fetch_one(ctx.tx.conn())
                .await?
            }
            (_, Some("customer")) => {
                sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM customers WHERE id = $1 AND deleted_at IS NULL)")
                    .bind(id)
                    .fetch_one(ctx.tx.conn())
                    .await?
            }
            _ => sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM custom_records WHERE id = $1 AND module_id = $2 AND deleted_at IS NULL)",
            )
            .bind(id)
            .bind(o.module_id)
            .fetch_one(ctx.tx.conn())
            .await?,
        };
        if !ok {
            errors.insert(format!("{prefix}.{}", f.key), json!("points at something that does not exist"));
        }
        if Some(id) == self_id {
            errors.insert(format!("{prefix}.{}", f.key), json!("cannot link a record to itself"));
        }
    }
    for f in fields.iter().filter(|f| f.is_unique) {
        if errors.contains_key(&format!("{prefix}.{}", f.key)) {
            continue;
        }
        let Some(v) = data.get(&f.key).and_then(as_text) else { continue };
        // Serialise writers of the same value so two can't both pass.
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1 || ':' || $2 || ':' || lower($3), 0))")
            .bind(m.id.to_string())
            .bind(&f.key)
            .bind(&v)
            .execute(ctx.tx.conn())
            .await?;
        let clash: Option<String> = sqlx::query_scalar(&format!(
            "SELECT {label} FROM {table}
              WHERE {scope} AND deleted_at IS NULL AND ($4::uuid IS NULL OR id <> $4)
                AND lower({data}->>$2) = lower($3) LIMIT 1",
            label = st.label,
            table = st.table,
            scope = st.scope,
            data = st.data,
        ))
        .bind(m.id)
        .bind(&f.key)
        .bind(&v)
        .bind(self_id)
        .fetch_optional(ctx.tx.conn())
        .await?;
        if let Some(k) = clash {
            errors.insert(format!("{prefix}.{}", f.key), json!(format!("is already used by {k}")));
        }
    }
    if !errors.is_empty() {
        return Err(validation(errors));
    }
    Ok(data)
}

/// Where a module's values are kept: `custom_records.data` for user modules,
/// the `custom_data` column of the record's own table for entity modules.
/// Every query binds the module id as `$1`.
pub(crate) struct Store {
    pub table: &'static str,
    pub data: &'static str,
    pub scope: &'static str,
    /// SQL naming a row in messages.
    pub label: String,
    /// Validation errors are keyed `<prefix>.<field key>`.
    pub error_prefix: &'static str,
}

impl Store {
    pub fn of(m: &Module) -> Store {
        match m.entity.as_deref().and_then(super::entity::spec) {
            Some(e) => Store {
                table: e.table,
                data: "custom_data",
                scope: "$1::uuid IS NOT NULL",
                label: e.label.to_owned(),
                error_prefix: "custom",
            },
            None => Store {
                table: "custom_records",
                data: "data",
                scope: "module_id = $1",
                // Prefixes match ^[A-Z][A-Z0-9]{0,7}$ (checked by the database).
                label: format!(
                    "'{}' || '-' || CASE WHEN number < 10000 THEN lpad(number::text, 4, '0') ELSE number::text END",
                    m.number_prefix
                ),
                error_prefix: "data",
            },
        }
    }
}

fn object(v: &Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap_or_default()
}

/// Recompute formulas, hidden values and titles of every record (after a
/// field or the title field changes).
pub async fn recompute_all(ctx: &mut CompanyCtx, module_id: Uuid) -> AppResult<()> {
    let m = load_module(ctx, &module_id.to_string()).await?;
    let fields = load_fields(ctx, module_id, false).await?;
    if m.entity.is_some() {
        let st = Store::of(&m);
        let rows: Vec<(Uuid, Value)> =
            sqlx::query_as(&format!("SELECT id, custom_data FROM {} WHERE deleted_at IS NULL", st.table))
                .fetch_all(ctx.tx.conn())
                .await?;
        for (id, data) in rows {
            let mut d = object(&data);
            derive(&fields, &mut d);
            let d = Value::Object(d);
            if d != data {
                sqlx::query(&format!("UPDATE {} SET custom_data = $2 WHERE id = $1", st.table))
                    .bind(id)
                    .bind(&d)
                    .execute(ctx.tx.conn())
                    .await?;
            }
        }
        return Ok(());
    }
    let title_field = m.title_field_key.as_deref().and_then(|k| fields.iter().find(|f| f.key == k));
    let rows: Vec<(Uuid, i32, Value, String)> = sqlx::query_as(
        "SELECT id, number, data, title FROM custom_records WHERE module_id = $1 AND deleted_at IS NULL",
    )
    .bind(module_id)
    .fetch_all(ctx.tx.conn())
    .await?;
    for (id, number, data, title) in rows {
        let mut d = object(&data);
        derive(&fields, &mut d);
        let t = title_of(title_field, &d, &super::record_key(&m.number_prefix, number));
        let d = Value::Object(d);
        if d != data || t != title {
            sqlx::query("UPDATE custom_records SET data = $2, title = $3 WHERE id = $1")
                .bind(id)
                .bind(&d)
                .bind(&t)
                .execute(ctx.tx.conn())
                .await?;
        }
    }
    Ok(())
}

/// Titles only change through the same computation.
pub async fn retitle_all(ctx: &mut CompanyCtx, module_id: Uuid) -> AppResult<()> {
    recompute_all(ctx, module_id).await
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RecordDetail {
    pub record: Record,
    pub module: ModuleDetail,
    pub refs: HashMap<Uuid, RefLabel>,
    /// Records elsewhere that link here.
    pub related: Vec<RelatedGroup>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RelatedGroup {
    pub module_key: String,
    pub module_name: String,
    pub field_key: String,
    pub field_label: String,
    pub total: i64,
    pub items: Vec<RelatedItem>,
}

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct RelatedItem {
    pub id: Uuid,
    pub key: String,
    pub title: String,
}

async fn related(ctx: &mut CompanyCtx, r: &Record) -> AppResult<Vec<RelatedGroup>> {
    let links: Vec<(Uuid, String, String, String, String)> = sqlx::query_as(
        "SELECT m.id, m.key, m.plural_name, f.key, f.label FROM custom_fields f JOIN custom_modules m ON m.id = f.module_id
          WHERE f.field_type = 'relation' AND f.archived_at IS NULL AND m.deleted_at IS NULL AND m.is_active
            AND m.entity IS NULL AND f.options->>'module_id' = $1::text
          ORDER BY lower(m.plural_name), f.position",
    )
    .bind(r.module_id)
    .fetch_all(ctx.tx.conn())
    .await?;
    let filter = ctx.principal.decide(&CUSTOM_RECORDS_VIEW).scope_filter(&ctx.principal);
    let mut out = Vec::new();
    for (module_id, module_key, module_name, field_key, field_label) in links {
        let wh = "r.module_id = $1 AND r.deleted_at IS NULL AND r.data->>$2 = $3::text
                  AND (app_scope_permits($4, r.owner_user_id, r.branch_id, r.department_id) OR r.created_by = $5)";
        let total: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM custom_records r WHERE {wh}"))
            .bind(module_id)
            .bind(&field_key)
            .bind(r.id)
            .bind(&filter)
            .bind(ctx.user.user_id)
            .fetch_one(ctx.tx.conn())
            .await?;
        if total == 0 {
            continue;
        }
        let items: Vec<RelatedItem> = sqlx::query_as(&format!(
            "SELECT r.id, m.number_prefix || '-' || CASE WHEN r.number < 10000 THEN lpad(r.number::text, 4, '0') ELSE r.number::text END AS key,
                    r.title
               FROM custom_records r JOIN custom_modules m ON m.id = r.module_id WHERE {wh}
              ORDER BY r.number DESC LIMIT 10"
        ))
        .bind(module_id)
        .bind(&field_key)
        .bind(r.id)
        .bind(&filter)
        .bind(ctx.user.user_id)
        .fetch_all(ctx.tx.conn())
        .await?;
        out.push(RelatedGroup { module_key, module_name, field_key, field_label, total, items });
    }
    Ok(out)
}

async fn record_detail(ctx: &mut CompanyCtx, r: Record) -> AppResult<RecordDetail> {
    let m = load_module(ctx, &r.module_id.to_string()).await?;
    let module = detail(ctx, m).await?;
    let active: Vec<Field> = module.fields.iter().filter(|f| f.archived_at.is_none()).cloned().collect();
    let refs = refs_for(ctx, &active, &[&r.data]).await?;
    let related = related(ctx, &r).await?;
    Ok(RecordDetail { record: r, module, refs, related })
}

#[utoipa::path(get, path = "/api/v1/custom/records/{id}", tag = "custom", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path, description = "Record id")),
    responses((status = 200, body = RecordDetail), (status = 403), (status = 404)))]
pub async fn get(mut ctx: CompanyCtx, Path(id): Path<Uuid>) -> AppResult<Json<RecordDetail>> {
    ctx.principal.require(&CUSTOM_RECORDS_VIEW)?;
    let r = load(&mut ctx, id).await?;
    let d = record_detail(&mut ctx, r).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateRecord {
    /// Values by field key.
    #[serde(default)]
    #[schema(value_type = Object)]
    pub data: Map<String, Value>,
    /// Defaults to the caller.
    #[serde(default)]
    pub owner_user_id: Option<Uuid>,
}

#[utoipa::path(post, path = "/api/v1/custom/modules/{key}/records", tag = "custom", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("key" = String, Path, description = "Module key or id")),
    request_body = CreateRecord,
    responses((status = 201, body = RecordDetail), (status = 403), (status = 404), (status = 422)))]
pub async fn create(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(key): Path<String>,
    Json(req): Json<CreateRecord>,
) -> AppResult<(StatusCode, Json<RecordDetail>)> {
    ctx.principal.require(&CUSTOM_RECORDS_CREATE)?;
    let m = load_user_module(&mut ctx, &key).await?;
    if !m.is_active {
        return Err(invalid("module", "is switched off; turn it on to add records"));
    }
    let owner = req.owner_user_id.unwrap_or(ctx.user.user_id);
    let (branch_id, department_id) = owner_placement(&mut ctx, "owner_user_id", owner).await?;
    let placed = RecordAttrs { owner_user_id: Some(owner), branch_id, department_id };
    ctx.principal.require_for(&CUSTOM_RECORDS_CREATE, &placed)?;
    let fields = load_fields(&mut ctx, m.id, false).await?;
    let data = build_data(&mut ctx, &m, &fields, Map::new(), &req.data, None).await?;
    let number: i32 = sqlx::query_scalar(
        "UPDATE custom_modules SET next_number = next_number + 1 WHERE id = $1 RETURNING next_number - 1",
    )
    .bind(m.id)
    .fetch_one(ctx.tx.conn())
    .await?;
    let title_field = m.title_field_key.as_deref().and_then(|k| fields.iter().find(|f| f.key == k));
    let title = title_of(title_field, &data, &super::record_key(&m.number_prefix, number));
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO custom_records (company_id, module_id, number, data, title, owner_user_id, branch_id, department_id,
                                     created_by, updated_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $9) RETURNING id",
    )
    .bind(ctx.company_id())
    .bind(m.id)
    .bind(number)
    .bind(Value::Object(data))
    .bind(&title)
    .bind(owner)
    .bind(branch_id)
    .bind(department_id)
    .bind(ctx.user.user_id)
    .fetch_one(ctx.tx.conn())
    .await?;
    ctx.audit(
        &meta,
        "custom.record.created",
        "custom_record",
        id,
        json!({ "module": m.key, "key": super::record_key(&m.number_prefix, number), "title": title }),
    )
    .await?;
    let r = load(&mut ctx, id).await?;
    let d = record_detail(&mut ctx, r).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(d)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateRecord {
    pub version: i32,
    /// Only the keys given change; `null` or `""` clears a value.
    #[serde(default)]
    #[schema(value_type = Object)]
    pub data: Map<String, Value>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<Uuid>)]
    pub owner_user_id: Option<Option<Uuid>>,
}

#[utoipa::path(patch, path = "/api/v1/custom/records/{id}", tag = "custom", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path, description = "Record id")),
    request_body = UpdateRecord,
    responses((status = 200, body = RecordDetail), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn update(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<UpdateRecord>,
) -> AppResult<Json<RecordDetail>> {
    ctx.principal.require(&CUSTOM_RECORDS_EDIT)?;
    let cur = load(&mut ctx, id).await?;
    if !cur.can_edit {
        return Err(AppError::Forbidden("`custom.records.edit` does not cover this record".into()));
    }
    if cur.version != req.version {
        return Err(stale());
    }
    let m = load_module(&mut ctx, &cur.module_id.to_string()).await?;
    if !m.is_active {
        return Err(invalid("module", "is switched off; records are read-only"));
    }
    let (mut owner, mut branch_id, mut department_id) = (cur.owner_user_id, cur.branch_id, cur.department_id);
    if let Some(new_owner) = req.owner_user_id
        && new_owner != cur.owner_user_id
    {
        let Some(u) = new_owner else { return Err(invalid("owner_user_id", "a record needs an owner")) };
        let (b, d) = owner_placement(&mut ctx, "owner_user_id", u).await?;
        let placed = RecordAttrs { owner_user_id: Some(u), branch_id: b, department_id: d };
        ctx.principal.require_for(&CUSTOM_RECORDS_EDIT, &placed)?;
        (owner, branch_id, department_id) = (Some(u), b, d);
    }
    let fields = load_fields(&mut ctx, m.id, false).await?;
    let before = object(&cur.data);
    let data = build_data(&mut ctx, &m, &fields, before.clone(), &req.data, Some(cur.id)).await?;
    let title_field = m.title_field_key.as_deref().and_then(|k| fields.iter().find(|f| f.key == k));
    let title = title_of(title_field, &data, &cur.key);
    let changed: Vec<String> =
        fields.iter().filter(|f| before.get(&f.key) != data.get(&f.key)).map(|f| f.key.clone()).collect();
    let n = sqlx::query(
        "UPDATE custom_records SET data = $3, title = $4, owner_user_id = $5, branch_id = $6, department_id = $7,
                updated_by = $8
          WHERE id = $1 AND version = $2",
    )
    .bind(id)
    .bind(req.version)
    .bind(Value::Object(data))
    .bind(&title)
    .bind(owner)
    .bind(branch_id)
    .bind(department_id)
    .bind(ctx.user.user_id)
    .execute(ctx.tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(stale());
    }
    let mut changes = json!({ "fields": changed });
    if owner != cur.owner_user_id {
        changes["owner_user_id"] = json!({ "from": cur.owner_user_id, "to": owner });
    }
    ctx.audit(&meta, "custom.record.updated", "custom_record", id, changes).await?;
    let r = load(&mut ctx, id).await?;
    let d = record_detail(&mut ctx, r).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[utoipa::path(delete, path = "/api/v1/custom/records/{id}", tag = "custom", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path, description = "Record id")),
    responses((status = 204), (status = 403), (status = 404)))]
pub async fn delete(mut ctx: CompanyCtx, meta: ClientMeta, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    ctx.principal.require(&CUSTOM_RECORDS_DELETE)?;
    let r = load(&mut ctx, id).await?;
    if !r.can_delete {
        return Err(AppError::Forbidden("`custom.records.delete` does not cover this record".into()));
    }
    sqlx::query("UPDATE custom_records SET deleted_at = now() WHERE id = $1").bind(id).execute(ctx.tx.conn()).await?;
    ctx.audit(&meta, "custom.record.deleted", "custom_record", id, json!({ "key": r.key, "title": r.title })).await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(key: &str, t: &str) -> Field {
        Field {
            id: Uuid::nil(),
            module_id: Uuid::nil(),
            key: key.into(),
            label: key.into(),
            field_type: t.into(),
            required: false,
            is_unique: false,
            help_text: None,
            options: json!({}),
            position: 0,
            archived_at: None,
            version: 1,
        }
    }

    #[test]
    fn filters_are_checked() {
        let fields = vec![field("amount", "currency"), field("tags", "multi_select"), field("name", "text")];
        let ok = |f: &str, op: &str, v: Value| {
            check_filters(&fields, &[Condition { field: f.into(), op: op.into(), value: v }])
        };
        assert!(ok("amount", "gt", json!("100")).is_ok());
        assert!(ok("amount", "gt", json!("lots")).is_err());
        assert!(ok("tags", "contains", json!("vip")).is_ok());
        assert!(ok("tags", "gt", json!("vip")).is_err());
        assert!(ok("name", "in", json!(["a", "b"])).is_ok());
        assert!(ok("name", "in", json!("a")).is_err());
        assert!(ok("nope", "eq", json!("a")).is_err());
        assert!(ok("created_at", "gte", json!("2026-12-01")).is_ok());
        assert!(ok("name", "like", json!("a")).is_err());
    }

    #[test]
    fn filter_sql_binds_values() {
        let fields = vec![field("amount", "currency")];
        let mut qb = QueryBuilder::<Postgres>::new("SELECT 1 FROM custom_records r WHERE true");
        push_filter(&mut qb, &fields, &Condition { field: "amount".into(), op: "gte".into(), value: json!(5) })
            .unwrap();
        assert_eq!(
            qb.sql(),
            "SELECT 1 FROM custom_records r WHERE true AND ((r.data->>'amount')::numeric >= $1::numeric)"
        );
    }
}
