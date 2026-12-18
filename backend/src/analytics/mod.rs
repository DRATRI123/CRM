//! Analytics: widget queries over a fixed catalog (see [`catalog`]), compiled
//! to SQL that applies the caller's own view scope. A shared dashboard never
//! widens what anyone sees: each viewer's numbers come from their own access.

pub mod catalog;
pub mod dashboards;
pub mod forecast;

use std::collections::BTreeSet;

use axum::{
    Json,
    http::{HeaderValue, header},
    response::{IntoResponse, Response},
};
use chrono::{Datelike, Duration, NaiveDate};
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;
use uuid::Uuid;

use catalog::{Dim, Kind, Measure, Source, SourceInfo};

use crate::{
    auth::invalid,
    company::CompanyCtx,
    error::{AppError, AppResult},
    http::client::ClientMeta,
};

pub const GRAINS: [&str; 4] = ["day", "week", "month", "quarter"];
pub const PRESETS: [&str; 16] = [
    "today",
    "yesterday",
    "last_7_days",
    "last_30_days",
    "last_90_days",
    "this_week",
    "this_month",
    "last_month",
    "this_quarter",
    "last_quarter",
    "this_year",
    "last_year",
    "last_12_months",
    "next_30_days",
    "all_time",
    "custom",
];
const MAX_LIMIT: i64 = 50;
const MAX_EXPORT_ROWS: i64 = 10_000;

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, PartialEq)]
pub struct RangeSpec {
    /// One of the presets (`last_30_days`, `this_month`, `all_time`, `custom`, …).
    #[serde(default = "default_preset")]
    pub preset: String,
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
}

impl Default for RangeSpec {
    fn default() -> Self {
        RangeSpec { preset: default_preset(), from: None, to: None }
    }
}

fn default_preset() -> String {
    "last_30_days".into()
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, PartialEq)]
pub struct Filter {
    pub dim: String,
    /// `is` (default) or `is_not`.
    #[serde(default = "default_op")]
    pub op: String,
    /// Bucket key; `null` means “none”; `me` for person dimensions.
    pub value: Option<String>,
}

fn default_op() -> String {
    "is".into()
}

/// What a widget shows.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, PartialEq)]
pub struct Spec {
    pub source: String,
    #[serde(default = "default_measure")]
    pub measure: String,
    /// Which date the range applies to (defaults to the source's first).
    pub date_field: Option<String>,
    #[serde(default)]
    pub range: RangeSpec,
    /// A dimension key, or a time grain (`day`, `week`, `month`, `quarter`).
    pub group_by: Option<String>,
    #[serde(default)]
    pub filters: Vec<Filter>,
    /// Buckets to show for a dimension (1–50, default 10); the rest are folded into “other”.
    pub limit: Option<i64>,
    /// Also compute the previous period of equal length.
    #[serde(default)]
    pub compare: bool,
}

fn default_measure() -> String {
    "count".into()
}

enum Group {
    None,
    Dim(&'static Dim),
    Time(&'static str),
}

struct Compiled {
    source: &'static Source,
    measure: &'static Measure,
    date_sql: &'static str,
    range: Option<(NaiveDate, NaiveDate)>,
    group: Group,
    filters: Vec<(&'static Dim, bool, Option<String>)>,
    limit: i64,
}

/// Fixed per-request values bound as `$1`–`$5`.
struct Env {
    scope: serde_json::Value,
    tz: String,
    user: Uuid,
    today: NaiveDate,
    currency: String,
}

/// Inclusive local-date bounds of a preset (None: all time).
pub fn resolve_range(r: &RangeSpec, today: NaiveDate) -> AppResult<Option<(NaiveDate, NaiveDate)>> {
    let d = |n: i64| today - Duration::days(n);
    let month_start = |y: i32, m: u32| NaiveDate::from_ymd_opt(y, m, 1).unwrap_or(today);
    let add_months = |date: NaiveDate, n: i32| {
        let total = date.year() * 12 + date.month0() as i32 + n;
        month_start(total.div_euclid(12), total.rem_euclid(12) as u32 + 1)
    };
    let this_month = month_start(today.year(), today.month());
    let quarter = month_start(today.year(), (today.month0() / 3) * 3 + 1);
    let year = month_start(today.year(), 1);
    let pred = |x: NaiveDate| x.pred_opt().unwrap_or(x);
    let range = match r.preset.as_str() {
        "today" => (today, today),
        "yesterday" => (d(1), d(1)),
        "last_7_days" => (d(6), today),
        "last_30_days" => (d(29), today),
        "last_90_days" => (d(89), today),
        "this_week" => (d(today.weekday().num_days_from_monday() as i64), today),
        "this_month" => (this_month, pred(add_months(this_month, 1))),
        "last_month" => (add_months(this_month, -1), pred(this_month)),
        "this_quarter" => (quarter, pred(add_months(quarter, 3))),
        "last_quarter" => (add_months(quarter, -3), pred(quarter)),
        "this_year" => (year, pred(add_months(year, 12))),
        "last_year" => (add_months(year, -12), pred(year)),
        "last_12_months" => (add_months(this_month, -11), today),
        "next_30_days" => (today, today + Duration::days(29)),
        "all_time" => return Ok(None),
        "custom" => {
            let (Some(from), Some(to)) = (r.from, r.to) else {
                return Err(invalid("range", "a custom range needs from and to"));
            };
            if from > to {
                return Err(invalid("range", "from must not be after to"));
            }
            if (to - from).num_days() > 366 * 20 {
                return Err(invalid("range", "a range may span at most 20 years"));
            }
            (from, to)
        }
        _ => return Err(invalid("range", "unknown range")),
    };
    Ok(Some(range))
}

/// First day of the time bucket containing `d`.
fn bucket_start(grain: &str, d: NaiveDate) -> NaiveDate {
    match grain {
        "week" => d - Duration::days(d.weekday().num_days_from_monday() as i64),
        "month" => d.with_day(1).unwrap_or(d),
        "quarter" => NaiveDate::from_ymd_opt(d.year(), (d.month0() / 3) * 3 + 1, 1).unwrap_or(d),
        _ => d,
    }
}

fn bucket_end(grain: &str, start: NaiveDate) -> NaiveDate {
    let months = |n: u32| {
        let total = start.year() * 12 + start.month0() as i32 + n as i32;
        NaiveDate::from_ymd_opt(total.div_euclid(12), total.rem_euclid(12) as u32 + 1, 1)
            .and_then(|x| x.pred_opt())
            .unwrap_or(start)
    };
    match grain {
        "week" => start + Duration::days(6),
        "month" => months(1),
        "quarter" => months(3),
        _ => start,
    }
}

fn bucket_count(grain: &str, from: NaiveDate, to: NaiveDate) -> i64 {
    let days = (to - from).num_days() + 1;
    let months = (to.year() - from.year()) as i64 * 12 + to.month() as i64 - from.month() as i64 + 1;
    match grain {
        "day" => days,
        "week" => days / 7 + 2,
        "month" => months,
        _ => months / 3 + 2,
    }
}

fn max_buckets(grain: &str) -> i64 {
    match grain {
        "day" => 400,
        "week" => 260,
        "month" => 240,
        _ => 80,
    }
}

impl Spec {
    fn compile(&self, ctx: &CompanyCtx, today: NaiveDate) -> AppResult<Compiled> {
        let source = catalog::source(&self.source).ok_or_else(|| invalid("source", "unknown data source"))?;
        ctx.principal.require(source.permission)?;
        let measure = source.measure(&self.measure).ok_or_else(|| invalid("measure", "unknown measure"))?;
        let date = match self.date_field.as_deref() {
            None | Some("") => &source.dates[0],
            Some(k) => source.date(k).ok_or_else(|| invalid("date_field", "unknown date"))?,
        };
        let range = resolve_range(&self.range, today)?;
        let group = match self.group_by.as_deref() {
            None | Some("") => Group::None,
            Some(g) => match GRAINS.iter().find(|x| **x == g) {
                Some(grain) => Group::Time(grain),
                None => Group::Dim(source.dim(g).ok_or_else(|| invalid("group_by", "unknown grouping"))?),
            },
        };
        if self.filters.len() > 10 {
            return Err(invalid("filters", "at most 10 filters"));
        }
        let mut filters = Vec::with_capacity(self.filters.len());
        for f in &self.filters {
            let dim = source.dim(&f.dim).ok_or_else(|| invalid("filters", "unknown filter field"))?;
            let not = match f.op.as_str() {
                "is" => false,
                "is_not" => true,
                _ => return Err(invalid("filters", "operator must be is or is_not")),
            };
            let value = match f.value.as_deref().map(str::trim) {
                None | Some("") => None,
                Some("me") if dim.person => Some(ctx.user.user_id.to_string()),
                Some(v) if v.len() > 200 => return Err(invalid("filters", "value is too long")),
                Some(v) if !dim.values.is_empty() && !dim.values.contains(&v) => {
                    return Err(invalid("filters", "unknown value"));
                }
                Some(v) => Some(v.to_owned()),
            };
            filters.push((dim, not, value));
        }
        let limit = self.limit.unwrap_or(10);
        if !(1..=MAX_LIMIT).contains(&limit) {
            return Err(invalid("limit", "must be between 1 and 50"));
        }
        Ok(Compiled { source, measure, date_sql: date.sql, range, group, filters, limit })
    }
}

impl Compiled {
    /// `FROM … JOIN …` and `WHERE …` with filters bound from `$8`; returns the next free parameter.
    fn sql_from_where(&self, extra: &[&'static Dim]) -> (String, String, usize) {
        let mut joins = BTreeSet::new();
        let mut dims: Vec<&Dim> = extra.to_vec();
        dims.extend(self.filters.iter().map(|f| f.0));
        if let Group::Dim(d) = self.group {
            dims.push(d);
        }
        for d in dims {
            if !d.join.is_empty() {
                joins.insert(d.join);
            }
        }
        let s = self.source;
        let mut wh = format!(
            "{} AND {}
             AND $2::text IS NOT NULL AND $3::uuid IS NOT NULL AND $4::date IS NOT NULL AND $5::text IS NOT NULL
             AND ($6::date IS NULL OR {d} >= $6) AND ($7::date IS NULL OR {d} <= $7)",
            s.base,
            s.scope,
            d = self.date_sql
        );
        if self.measure.kind == Kind::Money
            && let Some(cur) = s.currency
        {
            wh.push_str(&format!(" AND {cur} = $5"));
        }
        let mut n = 8;
        for (dim, not, _) in &self.filters {
            let op = if *not { "IS DISTINCT FROM" } else { "IS NOT DISTINCT FROM" };
            wh.push_str(&format!(" AND ({}) {op} ${n}::text", dim.key_sql));
            n += 1;
        }
        let from = format!("{} {}", s.from, joins.into_iter().collect::<Vec<_>>().join(" "));
        (from, wh, n)
    }
}

macro_rules! bind_env {
    ($q:expr, $env:expr, $range:expr, $c:expr) => {{
        let mut q = $q
            .bind(&$env.scope)
            .bind(&$env.tz)
            .bind($env.user)
            .bind($env.today)
            .bind(&$env.currency)
            .bind($range.map(|r: (NaiveDate, NaiveDate)| r.0))
            .bind($range.map(|r: (NaiveDate, NaiveDate)| r.1));
        for f in &$c.filters {
            q = q.bind(f.2.clone());
        }
        q
    }};
}

async fn env(ctx: &mut CompanyCtx, source: &Source) -> AppResult<Env> {
    let scope = ctx.principal.decide(source.permission).scope_filter(&ctx.principal);
    let tz: String = sqlx::query_scalar("SELECT timezone FROM companies WHERE id = $1")
        .bind(ctx.company_id())
        .fetch_one(ctx.tx.conn())
        .await?;
    let today = crate::sales::today(ctx).await?;
    let currency = crate::sales::company_currency(ctx).await?;
    Ok(Env { scope, tz, user: ctx.user.user_id, today, currency })
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Point {
    /// Bucket key: a date for time groupings, otherwise the dimension value (null = none).
    pub key: Option<String>,
    pub label: Option<String>,
    pub value: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct QueryResult {
    pub kind: Kind,
    /// Set for money measures: only records in this currency are counted.
    pub currency: Option<String>,
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
    pub total: Option<String>,
    /// Same measure over the previous period of equal length (when asked).
    pub previous: Option<String>,
    pub previous_from: Option<NaiveDate>,
    pub previous_to: Option<NaiveDate>,
    pub group_by: Option<String>,
    pub points: Vec<Point>,
    /// Sum of the buckets beyond the limit (additive measures only).
    pub other: Option<String>,
    pub record: &'static str,
}

async fn total(
    ctx: &mut CompanyCtx,
    c: &Compiled,
    env: &Env,
    range: Option<(NaiveDate, NaiveDate)>,
) -> AppResult<Option<String>> {
    let (from, wh, _) = c.sql_from_where(&[]);
    let sql = format!("SELECT ({})::text FROM {from} WHERE {wh}", c.measure.sql);
    Ok(bind_env!(sqlx::query_scalar::<_, Option<String>>(&sql), env, range, c).fetch_one(ctx.tx.conn()).await?)
}

fn zero(kind: Kind) -> &'static str {
    match kind {
        Kind::Money => "0.00",
        _ => "0",
    }
}

/// Run a compiled spec.
pub(crate) async fn run(ctx: &mut CompanyCtx, spec: &Spec) -> AppResult<QueryResult> {
    let today = crate::sales::today(ctx).await?;
    let c = spec.compile(ctx, today)?;
    let env = env(ctx, c.source).await?;
    let mut range = c.range;
    let total_value = total(ctx, &c, &env, range).await?;
    let (previous, prev_range) = match (spec.compare, c.range) {
        (true, Some((from, to))) => {
            let len = (to - from).num_days() + 1;
            let p = (from - Duration::days(len), from - Duration::days(1));
            (total(ctx, &c, &env, Some(p)).await?, Some(p))
        }
        _ => (None, None),
    };
    let mut points = Vec::new();
    let mut other = None;
    match c.group {
        Group::None => {}
        Group::Dim(dim) => {
            let (from, wh, _) = c.sql_from_where(&[]);
            let label = dim.label_sql.unwrap_or(dim.key_sql);
            let order = match dim.order {
                Some(o) => format!("{o} ASC NULLS LAST, ({}) DESC NULLS LAST", c.measure.sql),
                None => format!("({}) DESC NULLS LAST", c.measure.sql),
            };
            let sql = format!(
                "SELECT ({k}) AS k, min({label}) AS l, ({m})::text AS v
                   FROM {from} WHERE {wh}
                  GROUP BY 1 ORDER BY {order}, 1 LIMIT {lim}",
                k = dim.key_sql,
                m = c.measure.sql,
                lim = c.limit + 1
            );
            let rows: Vec<(Option<String>, Option<String>, Option<String>)> =
                bind_env!(sqlx::query_as(&sql), env, range, c).fetch_all(ctx.tx.conn()).await?;
            let more = rows.len() as i64 > c.limit;
            points = rows
                .into_iter()
                .take(c.limit as usize)
                .map(|(key, label, value)| Point { key, label, value })
                .collect();
            if more && c.measure.additive {
                other = Some(remainder(total_value.as_deref(), &points));
            }
        }
        Group::Time(grain) => {
            let (from, wh, _) = c.sql_from_where(&[]);
            if range.is_none() {
                let sql = format!("SELECT min({d}), max({d}) FROM {from} WHERE {wh}", d = c.date_sql);
                let (lo, hi): (Option<NaiveDate>, Option<NaiveDate>) =
                    bind_env!(sqlx::query_as(&sql), env, range, c).fetch_one(ctx.tx.conn()).await?;
                range = lo.zip(hi).map(|(lo, hi)| (lo, hi.max(today).min(lo + Duration::days(366 * 20))));
            }
            if let Some((lo, hi)) = range {
                if bucket_count(grain, lo, hi) > max_buckets(grain) {
                    return Err(invalid("group_by", "too many points for this range: pick a coarser grouping"));
                }
                let sql = format!(
                    "WITH agg AS (SELECT date_trunc('{grain}', {d})::date AS k, ({m})::text AS v
                                    FROM {from} WHERE {wh} GROUP BY 1)
                     SELECT s::date, agg.v
                       FROM generate_series(date_trunc('{grain}', $6::date), $7::date, interval '1 {grain}') s
                       LEFT JOIN agg ON agg.k = s::date
                      ORDER BY 1",
                    d = c.date_sql,
                    m = c.measure.sql
                );
                let rows: Vec<(NaiveDate, Option<String>)> =
                    bind_env!(sqlx::query_as(&sql), env, range, c).fetch_all(ctx.tx.conn()).await?;
                points = rows
                    .into_iter()
                    .map(|(k, v)| Point {
                        key: Some(k.to_string()),
                        label: None,
                        value: v.or_else(|| c.measure.additive.then(|| zero(c.measure.kind).to_owned())),
                    })
                    .collect();
            }
        }
    }
    Ok(QueryResult {
        kind: c.measure.kind,
        currency: (c.measure.kind == Kind::Money).then(|| env.currency.clone()),
        from: range.map(|r| r.0),
        to: range.map(|r| r.1),
        total: total_value.or_else(|| c.measure.additive.then(|| zero(c.measure.kind).to_owned())),
        previous,
        previous_from: prev_range.map(|r| r.0),
        previous_to: prev_range.map(|r| r.1),
        group_by: spec.group_by.clone().filter(|g| !g.is_empty()),
        points,
        other,
        record: c.source.record,
    })
}

/// Total minus the shown buckets, in exact decimal arithmetic on strings.
fn remainder(total: Option<&str>, points: &[Point]) -> String {
    let scale = |s: &str| s.split_once('.').map_or(0, |(_, f)| f.len());
    let digits = total
        .map(scale)
        .unwrap_or(0)
        .max(points.iter().filter_map(|p| p.value.as_deref()).map(scale).max().unwrap_or(0));
    let to_units = |s: &str| -> i128 {
        let (w, f) = s.split_once('.').unwrap_or((s, ""));
        let f = format!("{f:0<digits$}");
        format!("{w}{f}").parse().unwrap_or(0)
    };
    let shown: i128 = points.iter().filter_map(|p| p.value.as_deref()).map(to_units).sum();
    let rest = total.map(to_units).unwrap_or(0) - shown;
    if digits == 0 {
        return rest.to_string();
    }
    let sign = if rest < 0 { "-" } else { "" };
    let a = rest.unsigned_abs();
    let p = 10u128.pow(digits as u32);
    format!("{sign}{}.{:0digits$}", a / p, a % p)
}

/// Data sources, measures and dimensions the caller can use.
#[utoipa::path(get, path = "/api/v1/analytics/catalog", tag = "analytics", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 200, body = [SourceInfo])))]
pub async fn catalog_list(ctx: CompanyCtx) -> AppResult<Json<Vec<SourceInfo>>> {
    let list = catalog::SOURCES
        .iter()
        .filter(|s| ctx.principal.decide(s.permission).is_allowed())
        .map(SourceInfo::from)
        .collect();
    ctx.commit().await?;
    Ok(Json(list))
}

/// Compute a widget: total, optional previous period and buckets.
#[utoipa::path(post, path = "/api/v1/analytics/query", tag = "analytics", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    request_body = Spec,
    responses((status = 200, body = QueryResult), (status = 403), (status = 422)))]
pub async fn query(mut ctx: CompanyCtx, Json(spec): Json<Spec>) -> AppResult<Json<QueryResult>> {
    let r = run(&mut ctx, &spec).await?;
    ctx.commit().await?;
    Ok(Json(r))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct DrillRequest {
    pub spec: Spec,
    /// Narrow to one bucket of the grouping (its key).
    pub bucket: Option<String>,
    /// Narrow to the “none” bucket (records without a value).
    #[serde(default)]
    pub bucket_none: bool,
    pub page: Option<i64>,
    pub per_page: Option<i64>,
}

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct DrillRow {
    pub id: Uuid,
    pub title: Option<String>,
    /// Owner, assignee or (for leave) the leave type.
    pub person: Option<String>,
    pub date: Option<NaiveDate>,
    /// The record's contribution to the measure (absent for counts and rates).
    pub value: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DrillPage {
    pub record: &'static str,
    pub kind: Kind,
    pub data: Vec<DrillRow>,
    pub total: i64,
    pub page: i64,
    pub per_page: i64,
}

/// Narrow a compiled spec to a bucket: a time bucket narrows the range, a dimension bucket adds a filter.
fn narrow(c: &mut Compiled, r: &DrillRequest) -> AppResult<()> {
    match (&c.group, r.bucket.as_deref(), r.bucket_none) {
        (_, None, false) => {}
        (Group::Time(grain), Some(key), false) => {
            let start: NaiveDate = key.parse().map_err(|_| invalid("bucket", "must be a date"))?;
            if bucket_start(grain, start) != start {
                return Err(invalid("bucket", "not the start of a bucket"));
            }
            let end = bucket_end(grain, start);
            c.range = Some(match c.range {
                Some((lo, hi)) => (lo.max(start), hi.min(end)),
                None => (start, end),
            });
        }
        (Group::Dim(dim), key, none) => {
            let value = if none { None } else { key.map(str::to_owned) };
            c.filters.push((dim, false, value));
        }
        _ => return Err(invalid("bucket", "this widget has no such grouping")),
    }
    Ok(())
}

async fn drill_rows(
    ctx: &mut CompanyCtx,
    r: &DrillRequest,
    limit: i64,
    offset: i64,
) -> AppResult<(&'static Source, Kind, Vec<DrillRow>, i64)> {
    let today = crate::sales::today(ctx).await?;
    let mut c = r.spec.compile(ctx, today)?;
    narrow(&mut c, r)?;
    let env = env(ctx, c.source).await?;
    let (from, wh, n) = c.sql_from_where(&[]);
    let s = c.source;
    let sql = format!(
        "SELECT a.id, ({title})::text AS title, ({person})::text AS person, {d} AS date,
                ({v})::text AS value, count(*) OVER () AS total
           FROM {from} WHERE {wh}
          ORDER BY {d} DESC NULLS LAST, a.id
          LIMIT ${n} OFFSET ${o}",
        title = s.title,
        person = s.person,
        d = c.date_sql,
        v = c.measure.row.unwrap_or("NULL"),
        o = n + 1
    );
    let range = c.range;
    let rows: Vec<RawDrillRow> =
        bind_env!(sqlx::query_as(&sql), env, range, c).bind(limit).bind(offset).fetch_all(ctx.tx.conn()).await?;
    let total = match rows.first() {
        Some(r) => r.5,
        None if offset > 0 => {
            let (from, wh, _) = c.sql_from_where(&[]);
            let sql = format!("SELECT count(*) FROM {from} WHERE {wh}");
            bind_env!(sqlx::query_scalar(&sql), env, range, c).fetch_one(ctx.tx.conn()).await?
        }
        None => 0,
    };
    let data = rows
        .into_iter()
        .map(|(id, title, person, date, value, _)| DrillRow { id, title, person, date, value })
        .collect();
    Ok((s, c.measure.kind, data, total))
}

/// The records behind a widget or one of its buckets.
#[utoipa::path(post, path = "/api/v1/analytics/drill", tag = "analytics", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    request_body = DrillRequest,
    responses((status = 200, body = DrillPage), (status = 403), (status = 422)))]
pub async fn drill(mut ctx: CompanyCtx, Json(r): Json<DrillRequest>) -> AppResult<Json<DrillPage>> {
    let (page, per_page, offset) = crate::crm::paging(r.page, r.per_page);
    let (s, kind, data, total) = drill_rows(&mut ctx, &r, per_page, offset).await?;
    ctx.commit().await?;
    Ok(Json(DrillPage { record: s.record, kind, data, total, page, per_page }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ExportRequest {
    /// `summary` (the widget's buckets) or `records` (the records behind it, up to 10 000).
    pub what: String,
    #[serde(flatten)]
    pub drill: DrillRequest,
}

/// A CSV cell: quoted, and neutralised when a spreadsheet would read it as a formula.
type RawDrillRow = (Uuid, Option<String>, Option<String>, Option<NaiveDate>, Option<String>, i64);

pub fn csv_cell(v: &str) -> String {
    let v = if v.starts_with(['=', '+', '-', '@', '\t', '\r']) && v.parse::<f64>().is_err() {
        format!("'{v}")
    } else {
        v.to_owned()
    };
    format!("\"{}\"", v.replace('"', "\"\""))
}

pub fn csv_line(cells: &[&str]) -> String {
    let mut line = cells.iter().map(|c| csv_cell(c)).collect::<Vec<_>>().join(",");
    line.push_str("\r\n");
    line
}

/// Download a widget's buckets or records as CSV. Exports are audited.
#[utoipa::path(post, path = "/api/v1/analytics/export", tag = "analytics", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    request_body = ExportRequest,
    responses((status = 200, content_type = "text/csv", body = String), (status = 403), (status = 422)))]
pub async fn export(mut ctx: CompanyCtx, meta: ClientMeta, Json(r): Json<ExportRequest>) -> AppResult<Response> {
    let mut out = String::from("\u{feff}");
    let rows = match r.what.as_str() {
        "summary" => {
            let q = run(&mut ctx, &r.drill.spec).await?;
            out.push_str(&csv_line(&["bucket", "label", "value"]));
            for p in &q.points {
                out.push_str(&csv_line(&[
                    p.key.as_deref().unwrap_or(""),
                    p.label.as_deref().unwrap_or(""),
                    p.value.as_deref().unwrap_or(""),
                ]));
            }
            if let Some(o) = &q.other {
                out.push_str(&csv_line(&["other", "", o]));
            }
            out.push_str(&csv_line(&["total", "", q.total.as_deref().unwrap_or("")]));
            q.points.len()
        }
        "records" => {
            let (_, _, data, _) = drill_rows(&mut ctx, &r.drill, MAX_EXPORT_ROWS, 0).await?;
            out.push_str(&csv_line(&["id", "title", "person", "date", "value"]));
            for d in &data {
                let date = d.date.map(|x| x.to_string()).unwrap_or_default();
                out.push_str(&csv_line(&[
                    &d.id.to_string(),
                    d.title.as_deref().unwrap_or(""),
                    d.person.as_deref().unwrap_or(""),
                    &date,
                    d.value.as_deref().unwrap_or(""),
                ]));
            }
            data.len()
        }
        _ => return Err(invalid("what", "must be summary or records")),
    };
    let company = ctx.company_id();
    ctx.audit(
        &meta,
        "analytics.exported",
        "analytics",
        company,
        json!({ "what": r.what, "source": r.drill.spec.source, "measure": r.drill.spec.measure, "rows": rows }),
    )
    .await?;
    ctx.commit().await?;
    let name = format!("{}-{}.csv", r.drill.spec.source, r.what);
    let mut res = out.into_response();
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/csv; charset=utf-8"));
    h.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&format!("attachment; filename=\"{name}\""))
            .map_err(|e| AppError::Internal(anyhow::anyhow!(e)))?,
    );
    Ok(res)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    fn preset(p: &str, today: NaiveDate) -> Option<(NaiveDate, NaiveDate)> {
        resolve_range(&RangeSpec { preset: p.into(), from: None, to: None }, today).unwrap()
    }

    #[test]
    fn presets_resolve_in_local_dates() {
        let t = day(2026, 12, 17); // a Thursday
        assert_eq!(preset("today", t), Some((t, t)));
        assert_eq!(preset("last_7_days", t), Some((day(2026, 12, 11), t)));
        assert_eq!(preset("this_week", t), Some((day(2026, 12, 14), t)));
        assert_eq!(preset("this_month", t), Some((day(2026, 12, 1), day(2026, 12, 31))));
        assert_eq!(preset("last_month", t), Some((day(2026, 11, 1), day(2026, 11, 30))));
        assert_eq!(preset("this_quarter", t), Some((day(2026, 10, 1), day(2026, 12, 31))));
        assert_eq!(preset("last_quarter", t), Some((day(2026, 7, 1), day(2026, 9, 30))));
        assert_eq!(preset("last_year", t), Some((day(2025, 1, 1), day(2025, 12, 31))));
        assert_eq!(preset("last_12_months", t), Some((day(2026, 1, 1), t)));
        assert_eq!(preset("last_month", day(2027, 1, 5)), Some((day(2026, 12, 1), day(2026, 12, 31))));
        assert_eq!(preset("all_time", t), None);
        let bad = RangeSpec { preset: "custom".into(), from: Some(t), to: Some(day(2026, 1, 1)) };
        assert!(resolve_range(&bad, t).is_err());
        assert!(resolve_range(&RangeSpec { preset: "forever".into(), from: None, to: None }, t).is_err());
    }

    #[test]
    fn buckets_align_to_calendar() {
        assert_eq!(bucket_start("week", day(2026, 12, 17)), day(2026, 12, 14));
        assert_eq!(bucket_start("quarter", day(2026, 8, 30)), day(2026, 7, 1));
        assert_eq!(bucket_end("month", day(2028, 2, 1)), day(2028, 2, 29));
        assert_eq!(bucket_end("quarter", day(2026, 10, 1)), day(2026, 12, 31));
        assert_eq!(bucket_count("month", day(2026, 1, 1), day(2026, 12, 17)), 12);
    }

    #[test]
    fn remainder_is_exact() {
        let p = |v: &str| Point { key: None, label: None, value: Some(v.into()) };
        assert_eq!(remainder(Some("100.10"), &[p("40.05"), p("50.00")]), "10.05");
        assert_eq!(remainder(Some("7"), &[p("3"), p("4")]), "0");
        assert_eq!(remainder(Some("1.5"), &[p("2.0")]), "-0.5");
    }

    #[test]
    fn csv_cells_are_quoted_and_formula_safe() {
        assert_eq!(csv_cell("plain"), "\"plain\"");
        assert_eq!(csv_cell("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(csv_cell("=HYPERLINK(1)"), "\"'=HYPERLINK(1)\"");
        assert_eq!(csv_cell("-12.50"), "\"-12.50\"");
    }
}
