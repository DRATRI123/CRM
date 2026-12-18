//! Dashboards: grids of widgets over the analytics catalog. Private
//! dashboards belong to one person; shared ones are listed for everyone and
//! edited by people allowed to share. Widgets always compute with the
//! viewer's own access.

use axum::{
    Json,
    extract::{Path, Query},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::{Group, Spec, catalog::Kind};
use crate::{
    auth::invalid,
    authz::catalog::{ANALYTICS_DASHBOARDS_SHARE, ANALYTICS_DASHBOARDS_VIEW},
    company::{CompanyCtx, clean_optional, clean_required, diff, nullable, stale},
    error::{AppError, AppResult},
    http::client::ClientMeta,
};

pub const VIZ: [&str; 8] = ["kpi", "line", "column", "bar", "donut", "funnel", "table", "forecast"];
const WIDTHS: [i16; 5] = [3, 4, 6, 8, 12];
const MAX_WIDGETS: i64 = 40;

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct Dashboard {
    pub id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub owner_user_id: Uuid,
    pub owner_name: Option<String>,
    pub is_shared: bool,
    pub is_home: bool,
    pub widget_count: i64,
    pub updated_at: DateTime<Utc>,
    pub version: i32,
    #[sqlx(skip)]
    pub can_edit: bool,
}

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct Widget {
    pub id: Uuid,
    pub title: String,
    pub viz: String,
    #[schema(value_type = Object)]
    pub spec: Value,
    pub position: i32,
    pub width: i16,
    pub height: i16,
    pub version: i32,
    /// False when the viewer cannot see this widget's data source.
    #[sqlx(skip)]
    pub available: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DashboardDetail {
    #[serde(flatten)]
    pub dashboard: Dashboard,
    pub widgets: Vec<Widget>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TemplateInfo {
    pub key: &'static str,
    /// Widgets of the template the caller can see.
    pub widgets: usize,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DashboardList {
    pub data: Vec<Dashboard>,
    pub home_id: Option<Uuid>,
    pub can_share: bool,
    pub templates: Vec<TemplateInfo>,
}

const SELECT: &str = "SELECT d.id, d.name, d.description, d.owner_user_id,
        (SELECT coalesce(display_name, full_name) FROM users WHERE id = d.owner_user_id) AS owner_name,
        d.is_shared,
        EXISTS (SELECT 1 FROM dashboard_homes h WHERE h.dashboard_id = d.id AND h.user_id = $1) AS is_home,
        (SELECT count(*) FROM dashboard_widgets w WHERE w.dashboard_id = d.id) AS widget_count,
        d.updated_at, d.version
   FROM dashboards d";

fn can_edit(ctx: &CompanyCtx, d: &Dashboard) -> bool {
    d.owner_user_id == ctx.user.user_id
        || (d.is_shared && ctx.principal.decide(&ANALYTICS_DASHBOARDS_SHARE).is_allowed())
}

/// A live dashboard the caller may see (404 otherwise).
async fn load(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<Dashboard> {
    fetch(ctx, id, true).await
}

async fn fetch(ctx: &mut CompanyCtx, id: Uuid, visible_only: bool) -> AppResult<Dashboard> {
    let mut d: Dashboard = sqlx::query_as(&format!(
        "{SELECT} WHERE d.id = $2 AND d.deleted_at IS NULL AND (d.is_shared OR d.owner_user_id = $1 OR NOT $3)"
    ))
    .bind(ctx.user.user_id)
    .bind(id)
    .bind(visible_only)
    .fetch_optional(ctx.tx.conn())
    .await?
    .ok_or(AppError::NotFound)?;
    d.can_edit = can_edit(ctx, &d);
    Ok(d)
}

async fn load_editable(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<Dashboard> {
    let d = load(ctx, id).await?;
    if !d.can_edit {
        return Err(AppError::Forbidden(
            "only its owner, or people allowed to share, can change this dashboard".into(),
        ));
    }
    Ok(d)
}

fn source_allowed(ctx: &CompanyCtx, spec: &Value) -> bool {
    spec.get("source")
        .and_then(Value::as_str)
        .and_then(super::catalog::source)
        .is_some_and(|s| ctx.principal.decide(s.permission).is_allowed())
}

async fn detail(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<DashboardDetail> {
    let dashboard = load(ctx, id).await?;
    with_widgets(ctx, dashboard).await
}

async fn with_widgets(ctx: &mut CompanyCtx, dashboard: Dashboard) -> AppResult<DashboardDetail> {
    let id = dashboard.id;
    let mut widgets: Vec<Widget> = sqlx::query_as(
        "SELECT id, title, viz, spec, position, width, height, version
           FROM dashboard_widgets WHERE dashboard_id = $1 ORDER BY position, created_at",
    )
    .bind(id)
    .fetch_all(ctx.tx.conn())
    .await?;
    for w in &mut widgets {
        w.available = source_allowed(ctx, &w.spec);
    }
    Ok(DashboardDetail { dashboard, widgets })
}

/// Validate a widget: the spec compiles for the caller and suits the chart.
async fn clean_widget(ctx: &mut CompanyCtx, viz: &str, spec: &Value) -> AppResult<Value> {
    if !VIZ.contains(&viz) {
        return Err(invalid("viz", "unknown chart type"));
    }
    let parsed: Spec = serde_json::from_value(spec.clone()).map_err(|e| invalid("spec", &e.to_string()))?;
    let today = crate::sales::today(ctx).await?;
    let c = parsed.compile(ctx, today)?;
    let fits = match (viz, &c.group) {
        ("kpi", Group::None | Group::Time(_)) => true,
        ("line", Group::Time(_)) => true,
        ("column", Group::Time(_) | Group::Dim(_)) => true,
        ("bar" | "donut" | "funnel", Group::Dim(_)) => true,
        ("table", _) => true,
        ("forecast", Group::Time("month")) => matches!(c.measure.kind, Kind::Count | Kind::Money | Kind::Number),
        _ => false,
    };
    if !fits {
        return Err(invalid(
            "viz",
            match viz {
                "line" => "a line chart needs a grouping by time",
                "forecast" => "a forecast needs a monthly grouping of a count or a sum",
                "kpi" => "a number cannot be grouped by a field",
                _ => "this chart needs a grouping by a field",
            },
        ));
    }
    serde_json::to_value(&parsed).map_err(|e| AppError::Internal(e.into()))
}

/// Store specs in their full form (defaults filled in), as clients read them.
fn normalise(spec: Value) -> Value {
    serde_json::from_value::<Spec>(spec.clone()).ok().and_then(|s| serde_json::to_value(s).ok()).unwrap_or(spec)
}

fn check_size(width: i16, height: i16) -> AppResult<()> {
    if !WIDTHS.contains(&width) {
        return Err(invalid("width", "must be 3, 4, 6, 8 or 12 columns"));
    }
    if !(1..=3).contains(&height) {
        return Err(invalid("height", "must be 1, 2 or 3 rows"));
    }
    Ok(())
}

// ---------------------------------------------------------------- templates

struct TemplateWidget {
    title: &'static str,
    viz: &'static str,
    width: i16,
    height: i16,
    spec: Value,
}

fn tw(title: &'static str, viz: &'static str, width: i16, height: i16, spec: Value) -> TemplateWidget {
    TemplateWidget { title, viz, width, height, spec }
}

pub const TEMPLATES: [&str; 3] = ["business", "sales_team", "my_work"];

fn template(key: &str) -> Option<(&'static str, Vec<TemplateWidget>)> {
    let not_cancelled = json!([{ "dim": "status", "op": "is_not", "value": "cancelled" }]);
    let won = json!([{ "dim": "status", "value": "won" }]);
    let open = json!([{ "dim": "status", "value": "open" }]);
    Some(match key {
        "business" => (
            "Business overview",
            vec![
                tw(
                    "New leads",
                    "kpi",
                    3,
                    1,
                    json!({ "source": "leads", "range": { "preset": "last_30_days" }, "compare": true }),
                ),
                tw(
                    "Won revenue",
                    "kpi",
                    3,
                    1,
                    json!({ "source": "opportunities", "measure": "amount", "date_field": "closed",
                    "range": { "preset": "this_month" }, "filters": won, "compare": true }),
                ),
                tw(
                    "Weighted pipeline",
                    "kpi",
                    3,
                    1,
                    json!({ "source": "opportunities", "measure": "weighted",
                    "range": { "preset": "all_time" }, "filters": open }),
                ),
                tw(
                    "Orders booked",
                    "kpi",
                    3,
                    1,
                    json!({ "source": "orders", "measure": "total",
                    "range": { "preset": "this_month" }, "filters": not_cancelled, "compare": true }),
                ),
                tw(
                    "Order value by month",
                    "line",
                    8,
                    2,
                    json!({ "source": "orders", "measure": "total",
                    "range": { "preset": "last_12_months" }, "group_by": "month", "filters": not_cancelled }),
                ),
                tw(
                    "Leads by source",
                    "donut",
                    4,
                    2,
                    json!({ "source": "leads", "range": { "preset": "last_90_days" },
                    "group_by": "source", "limit": 6 }),
                ),
                tw(
                    "Open pipeline by stage",
                    "funnel",
                    6,
                    2,
                    json!({ "source": "opportunities", "measure": "amount",
                    "range": { "preset": "all_time" }, "group_by": "stage", "filters": open }),
                ),
                tw(
                    "Order value forecast",
                    "forecast",
                    6,
                    2,
                    json!({ "source": "orders", "measure": "total",
                    "range": { "preset": "last_12_months" }, "group_by": "month", "filters": not_cancelled }),
                ),
                tw(
                    "Top customers",
                    "bar",
                    6,
                    2,
                    json!({ "source": "orders", "measure": "total",
                    "range": { "preset": "last_12_months" }, "group_by": "customer", "filters": not_cancelled, "limit": 8 }),
                ),
                tw(
                    "Leave taken by type",
                    "column",
                    6,
                    2,
                    json!({ "source": "leave", "measure": "days",
                    "range": { "preset": "this_year" }, "group_by": "type",
                    "filters": [{ "dim": "status", "value": "approved" }] }),
                ),
            ],
        ),
        "sales_team" => (
            "Sales team",
            vec![
                tw(
                    "Win rate",
                    "kpi",
                    3,
                    1,
                    json!({ "source": "opportunities", "measure": "win_rate", "date_field": "closed",
                    "range": { "preset": "last_90_days" }, "compare": true }),
                ),
                tw(
                    "Average deal won",
                    "kpi",
                    3,
                    1,
                    json!({ "source": "opportunities", "measure": "average",
                    "date_field": "closed", "range": { "preset": "last_90_days" }, "filters": won, "compare": true }),
                ),
                tw(
                    "Quote acceptance",
                    "kpi",
                    3,
                    1,
                    json!({ "source": "quotations", "measure": "acceptance_rate",
                    "date_field": "decided", "range": { "preset": "last_90_days" }, "compare": true }),
                ),
                tw(
                    "Overdue tasks",
                    "kpi",
                    3,
                    1,
                    json!({ "source": "tasks", "range": { "preset": "all_time" },
                    "filters": [{ "dim": "due_state", "value": "overdue" }] }),
                ),
                tw(
                    "Won revenue by person",
                    "bar",
                    6,
                    2,
                    json!({ "source": "opportunities", "measure": "amount",
                    "date_field": "closed", "range": { "preset": "this_quarter" }, "group_by": "owner", "filters": won }),
                ),
                tw(
                    "New leads by week",
                    "column",
                    6,
                    2,
                    json!({ "source": "leads", "range": { "preset": "last_90_days" },
                    "group_by": "week" }),
                ),
                tw(
                    "Weighted pipeline by person",
                    "table",
                    6,
                    2,
                    json!({ "source": "opportunities", "measure": "weighted",
                    "range": { "preset": "all_time" }, "group_by": "owner", "filters": open }),
                ),
                tw(
                    "Open tasks by assignee",
                    "bar",
                    6,
                    2,
                    json!({ "source": "tasks", "range": { "preset": "all_time" },
                    "group_by": "assignee", "filters": [{ "dim": "status", "op": "is_not", "value": "done" }] }),
                ),
            ],
        ),
        "my_work" => (
            "My work",
            vec![
                tw(
                    "My overdue tasks",
                    "kpi",
                    3,
                    1,
                    json!({ "source": "tasks", "range": { "preset": "all_time" },
                    "filters": [{ "dim": "assignee", "value": "me" }, { "dim": "due_state", "value": "overdue" }] }),
                ),
                tw(
                    "Tasks I finished",
                    "kpi",
                    3,
                    1,
                    json!({ "source": "tasks", "date_field": "completed",
                    "range": { "preset": "this_month" }, "filters": [{ "dim": "assignee", "value": "me" }], "compare": true }),
                ),
                tw(
                    "My new leads",
                    "kpi",
                    3,
                    1,
                    json!({ "source": "leads", "range": { "preset": "this_month" },
                    "filters": [{ "dim": "owner", "value": "me" }], "compare": true }),
                ),
                tw(
                    "My weighted pipeline",
                    "kpi",
                    3,
                    1,
                    json!({ "source": "opportunities", "measure": "weighted",
                    "range": { "preset": "all_time" }, "filters": [{ "dim": "owner", "value": "me" }, { "dim": "status", "value": "open" }] }),
                ),
                tw(
                    "My open tasks",
                    "donut",
                    4,
                    2,
                    json!({ "source": "tasks", "range": { "preset": "all_time" }, "group_by": "due_state",
                    "filters": [{ "dim": "assignee", "value": "me" }, { "dim": "status", "op": "is_not", "value": "done" }] }),
                ),
                tw(
                    "My won deals by month",
                    "column",
                    8,
                    2,
                    json!({ "source": "opportunities", "measure": "amount",
                    "date_field": "closed", "range": { "preset": "last_12_months" }, "group_by": "month",
                    "filters": [{ "dim": "owner", "value": "me" }, { "dim": "status", "value": "won" }] }),
                ),
                tw(
                    "My leads by status",
                    "bar",
                    6,
                    2,
                    json!({ "source": "leads", "range": { "preset": "last_90_days" },
                    "group_by": "status", "filters": [{ "dim": "owner", "value": "me" }] }),
                ),
                tw(
                    "My leave this year",
                    "kpi",
                    6,
                    1,
                    json!({ "source": "leave", "measure": "days", "range": { "preset": "this_year" },
                    "filters": [{ "dim": "person", "value": "me" }, { "dim": "status", "value": "approved" }] }),
                ),
            ],
        ),
        _ => return None,
    })
}

// ---------------------------------------------------------------- handlers

/// Dashboards the caller can open: their own and shared ones.
#[utoipa::path(get, path = "/api/v1/dashboards", tag = "analytics", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 200, body = DashboardList), (status = 403)))]
pub async fn list(mut ctx: CompanyCtx) -> AppResult<Json<DashboardList>> {
    ctx.principal.require(&ANALYTICS_DASHBOARDS_VIEW)?;
    let mut data: Vec<Dashboard> = sqlx::query_as(&format!(
        "{SELECT} WHERE d.deleted_at IS NULL AND (d.is_shared OR d.owner_user_id = $1)
          ORDER BY d.owner_user_id <> $1, lower(d.name)"
    ))
    .bind(ctx.user.user_id)
    .fetch_all(ctx.tx.conn())
    .await?;
    for d in &mut data {
        d.can_edit = can_edit(&ctx, d);
    }
    let home_id = data.iter().find(|d| d.is_home).map(|d| d.id);
    let templates = TEMPLATES
        .iter()
        .filter_map(|k| {
            let (_, ws) = template(k)?;
            let n = ws.iter().filter(|w| source_allowed(&ctx, &w.spec)).count();
            (n > 0).then_some(TemplateInfo { key: k, widgets: n })
        })
        .collect();
    let can_share = ctx.principal.decide(&ANALYTICS_DASHBOARDS_SHARE).is_allowed();
    ctx.commit().await?;
    Ok(Json(DashboardList { data, home_id, can_share, templates }))
}

#[utoipa::path(get, path = "/api/v1/dashboards/{id}", tag = "analytics", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path, description = "Dashboard")),
    responses((status = 200, body = DashboardDetail), (status = 404)))]
pub async fn get(mut ctx: CompanyCtx, Path(id): Path<Uuid>) -> AppResult<Json<DashboardDetail>> {
    ctx.principal.require(&ANALYTICS_DASHBOARDS_VIEW)?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateDashboard {
    pub name: Option<String>,
    pub description: Option<String>,
    /// Start from a template (`business`, `sales_team`, `my_work`); widgets the caller cannot see are left out.
    pub template: Option<String>,
    /// Copy the widgets of a dashboard the caller can open.
    pub copy_from: Option<Uuid>,
}

#[utoipa::path(post, path = "/api/v1/dashboards", tag = "analytics", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    request_body = CreateDashboard,
    responses((status = 201, body = DashboardDetail), (status = 403), (status = 422)))]
pub async fn create(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Json(req): Json<CreateDashboard>,
) -> AppResult<(http::StatusCode, Json<DashboardDetail>)> {
    ctx.principal.require(&ANALYTICS_DASHBOARDS_VIEW)?;
    let mut widgets: Vec<TemplateWidget> = Vec::new();
    let mut default_name = None;
    if let Some(key) = req.template.as_deref() {
        let (name, ws) = template(key).ok_or_else(|| invalid("template", "unknown template"))?;
        default_name = Some(name.to_owned());
        widgets = ws.into_iter().filter(|w| source_allowed(&ctx, &w.spec)).collect();
    }
    let mut copied: Vec<Widget> = Vec::new();
    if let Some(src) = req.copy_from {
        let d = detail(&mut ctx, src).await?;
        default_name = Some(format!("{} (copy)", d.dashboard.name).chars().take(120).collect());
        copied = d.widgets;
    }
    let name = clean_required("name", req.name.as_deref().or(default_name.as_deref()).unwrap_or(""), 120)?;
    let description = clean_optional("description", req.description.as_deref().unwrap_or(""), 500)?;
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO dashboards (company_id, name, description, owner_user_id, created_by, updated_by)
         VALUES ($1, $2, $3, $4, $4, $4) RETURNING id",
    )
    .bind(ctx.company_id())
    .bind(&name)
    .bind(&description)
    .bind(ctx.user.user_id)
    .fetch_one(ctx.tx.conn())
    .await?;
    let rows: Vec<(String, String, Value, i16, i16)> = widgets
        .into_iter()
        .map(|w| (w.title.to_owned(), w.viz.to_owned(), normalise(w.spec), w.width, w.height))
        .chain(copied.into_iter().map(|w| (w.title, w.viz, w.spec, w.width, w.height)))
        .collect();
    for (i, (title, viz, spec, width, height)) in rows.into_iter().enumerate() {
        sqlx::query(
            "INSERT INTO dashboard_widgets (company_id, dashboard_id, title, viz, spec, position, width, height)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(ctx.company_id())
        .bind(id)
        .bind(title)
        .bind(viz)
        .bind(spec)
        .bind(i as i32)
        .bind(width)
        .bind(height)
        .execute(ctx.tx.conn())
        .await?;
    }
    // The first dashboard someone makes becomes their start page.
    sqlx::query(
        "INSERT INTO dashboard_homes (company_id, user_id, dashboard_id) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
    )
    .bind(ctx.company_id())
    .bind(ctx.user.user_id)
    .bind(id)
    .execute(ctx.tx.conn())
    .await?;
    ctx.audit(
        &meta,
        "analytics.dashboard.created",
        "dashboard",
        id,
        json!({ "name": name, "template": req.template, "copy_from": req.copy_from }),
    )
    .await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok((http::StatusCode::CREATED, Json(d)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateDashboard {
    pub name: Option<String>,
    #[serde(default, deserialize_with = "nullable")]
    pub description: Option<Option<String>>,
    /// Requires `analytics.dashboards.share`.
    pub is_shared: Option<bool>,
    pub version: i32,
}

#[utoipa::path(patch, path = "/api/v1/dashboards/{id}", tag = "analytics", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path, description = "Dashboard")),
    request_body = UpdateDashboard,
    responses((status = 200, body = DashboardDetail), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn update(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<UpdateDashboard>,
) -> AppResult<Json<DashboardDetail>> {
    ctx.principal.require(&ANALYTICS_DASHBOARDS_VIEW)?;
    let cur = load_editable(&mut ctx, id).await?;
    if cur.version != req.version {
        return Err(stale());
    }
    let name = match &req.name {
        Some(n) => clean_required("name", n, 120)?,
        None => cur.name.clone(),
    };
    let description = match &req.description {
        Some(d) => clean_optional("description", d.as_deref().unwrap_or(""), 500)?,
        None => cur.description.clone(),
    };
    let shared = req.is_shared.unwrap_or(cur.is_shared);
    if shared != cur.is_shared {
        ctx.principal.require(&ANALYTICS_DASHBOARDS_SHARE)?;
    }
    let mut changes = Map::new();
    diff(&mut changes, "name", json!(cur.name), json!(name));
    diff(&mut changes, "description", json!(cur.description), json!(description));
    diff(&mut changes, "is_shared", json!(cur.is_shared), json!(shared));
    let n = sqlx::query(
        "UPDATE dashboards SET name = $3, description = $4, is_shared = $5, updated_by = $6
          WHERE id = $1 AND version = $2 AND deleted_at IS NULL",
    )
    .bind(id)
    .bind(req.version)
    .bind(&name)
    .bind(&description)
    .bind(shared)
    .bind(ctx.user.user_id)
    .execute(ctx.tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(stale());
    }
    if !shared && cur.is_shared {
        // No longer shared: others lose it as their start page.
        sqlx::query("DELETE FROM dashboard_homes WHERE dashboard_id = $1 AND user_id <> $2")
            .bind(id)
            .bind(cur.owner_user_id)
            .execute(ctx.tx.conn())
            .await?;
    }
    if !changes.is_empty() {
        ctx.audit(&meta, "analytics.dashboard.updated", "dashboard", id, Value::Object(changes)).await?;
    }
    // Someone who just unshared another person's dashboard still gets the result back.
    let dashboard = fetch(&mut ctx, id, false).await?;
    let d = with_widgets(&mut ctx, dashboard).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[utoipa::path(delete, path = "/api/v1/dashboards/{id}", tag = "analytics", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path, description = "Dashboard")),
    responses((status = 204), (status = 403), (status = 404)))]
pub async fn delete(mut ctx: CompanyCtx, meta: ClientMeta, Path(id): Path<Uuid>) -> AppResult<http::StatusCode> {
    ctx.principal.require(&ANALYTICS_DASHBOARDS_VIEW)?;
    let cur = load_editable(&mut ctx, id).await?;
    sqlx::query("UPDATE dashboards SET deleted_at = now(), updated_by = $2 WHERE id = $1")
        .bind(id)
        .bind(ctx.user.user_id)
        .execute(ctx.tx.conn())
        .await?;
    sqlx::query("DELETE FROM dashboard_homes WHERE dashboard_id = $1").bind(id).execute(ctx.tx.conn()).await?;
    ctx.audit(&meta, "analytics.dashboard.deleted", "dashboard", id, json!({ "name": cur.name })).await?;
    ctx.commit().await?;
    Ok(http::StatusCode::NO_CONTENT)
}

/// Make a dashboard the caller's start page.
#[utoipa::path(put, path = "/api/v1/dashboards/{id}/home", tag = "analytics", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path, description = "Dashboard")),
    responses((status = 204), (status = 404)))]
pub async fn set_home(mut ctx: CompanyCtx, Path(id): Path<Uuid>) -> AppResult<http::StatusCode> {
    ctx.principal.require(&ANALYTICS_DASHBOARDS_VIEW)?;
    load(&mut ctx, id).await?;
    sqlx::query(
        "INSERT INTO dashboard_homes (company_id, user_id, dashboard_id) VALUES ($1, $2, $3)
         ON CONFLICT (company_id, user_id) DO UPDATE SET dashboard_id = EXCLUDED.dashboard_id, updated_at = now()",
    )
    .bind(ctx.company_id())
    .bind(ctx.user.user_id)
    .bind(id)
    .execute(ctx.tx.conn())
    .await?;
    ctx.commit().await?;
    Ok(http::StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct HomeQuery {
    /// Fall back to the first dashboard the caller can open when no start page is set.
    pub fallback: Option<bool>,
}

/// The caller's start dashboard, if any.
#[utoipa::path(get, path = "/api/v1/dashboards/home", tag = "analytics", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), HomeQuery),
    responses((status = 200, body = Option<DashboardDetail>)))]
pub async fn home(mut ctx: CompanyCtx, Query(q): Query<HomeQuery>) -> AppResult<Json<Option<DashboardDetail>>> {
    if !ctx.principal.decide(&ANALYTICS_DASHBOARDS_VIEW).is_allowed() {
        ctx.commit().await?;
        return Ok(Json(None));
    }
    let mut id: Option<Uuid> = sqlx::query_scalar(
        "SELECT h.dashboard_id FROM dashboard_homes h JOIN dashboards d ON d.id = h.dashboard_id
          WHERE h.user_id = $1 AND d.deleted_at IS NULL AND (d.is_shared OR d.owner_user_id = $1)",
    )
    .bind(ctx.user.user_id)
    .fetch_optional(ctx.tx.conn())
    .await?;
    if id.is_none() && q.fallback.unwrap_or(false) {
        id = sqlx::query_scalar(
            "SELECT id FROM dashboards WHERE deleted_at IS NULL AND (is_shared OR owner_user_id = $1)
              ORDER BY owner_user_id <> $1, created_at LIMIT 1",
        )
        .bind(ctx.user.user_id)
        .fetch_optional(ctx.tx.conn())
        .await?;
    }
    let d = match id {
        Some(id) => Some(detail(&mut ctx, id).await?),
        None => None,
    };
    ctx.commit().await?;
    Ok(Json(d))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct WidgetInput {
    pub title: String,
    pub viz: String,
    #[schema(value_type = Object)]
    pub spec: Value,
    pub width: Option<i16>,
    pub height: Option<i16>,
}

#[utoipa::path(post, path = "/api/v1/dashboards/{id}/widgets", tag = "analytics", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path, description = "Dashboard")),
    request_body = WidgetInput,
    responses((status = 201, body = DashboardDetail), (status = 403), (status = 404), (status = 422)))]
pub async fn add_widget(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<WidgetInput>,
) -> AppResult<(http::StatusCode, Json<DashboardDetail>)> {
    ctx.principal.require(&ANALYTICS_DASHBOARDS_VIEW)?;
    let d = load_editable(&mut ctx, id).await?;
    if d.widget_count >= MAX_WIDGETS {
        return Err(invalid("widgets", "a dashboard holds at most 40 widgets"));
    }
    let title = clean_required("title", &req.title, 120)?;
    let spec = clean_widget(&mut ctx, &req.viz, &req.spec).await?;
    let (width, height) = (req.width.unwrap_or(if req.viz == "kpi" { 3 } else { 6 }), req.height.unwrap_or(1));
    check_size(width, height)?;
    let wid: Uuid = sqlx::query_scalar(
        "INSERT INTO dashboard_widgets (company_id, dashboard_id, title, viz, spec, position, width, height)
         VALUES ($1, $2, $3, $4, $5,
                 (SELECT coalesce(max(position) + 1, 0) FROM dashboard_widgets WHERE dashboard_id = $2), $6, $7)
         RETURNING id",
    )
    .bind(ctx.company_id())
    .bind(id)
    .bind(&title)
    .bind(&req.viz)
    .bind(&spec)
    .bind(width)
    .bind(height)
    .fetch_one(ctx.tx.conn())
    .await?;
    sqlx::query("UPDATE dashboards SET updated_by = $2 WHERE id = $1")
        .bind(id)
        .bind(ctx.user.user_id)
        .execute(ctx.tx.conn())
        .await?;
    ctx.audit(
        &meta,
        "analytics.widget.added",
        "dashboard",
        id,
        json!({ "widget": wid, "title": title, "viz": req.viz }),
    )
    .await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok((http::StatusCode::CREATED, Json(d)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateWidget {
    pub title: Option<String>,
    pub viz: Option<String>,
    #[schema(value_type = Option<Object>)]
    pub spec: Option<Value>,
    pub width: Option<i16>,
    pub height: Option<i16>,
    pub version: i32,
}

#[utoipa::path(patch, path = "/api/v1/dashboards/{id}/widgets/{widget_id}", tag = "analytics", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path, description = "Dashboard"),
        ("widget_id" = Uuid, Path, description = "Widget")),
    request_body = UpdateWidget,
    responses((status = 200, body = DashboardDetail), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn update_widget(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path((id, wid)): Path<(Uuid, Uuid)>,
    Json(req): Json<UpdateWidget>,
) -> AppResult<Json<DashboardDetail>> {
    ctx.principal.require(&ANALYTICS_DASHBOARDS_VIEW)?;
    load_editable(&mut ctx, id).await?;
    let cur: Widget = sqlx::query_as(
        "SELECT id, title, viz, spec, position, width, height, version
           FROM dashboard_widgets WHERE id = $1 AND dashboard_id = $2",
    )
    .bind(wid)
    .bind(id)
    .fetch_optional(ctx.tx.conn())
    .await?
    .ok_or(AppError::NotFound)?;
    if cur.version != req.version {
        return Err(stale());
    }
    let title = match &req.title {
        Some(t) => clean_required("title", t, 120)?,
        None => cur.title.clone(),
    };
    let viz = req.viz.clone().unwrap_or_else(|| cur.viz.clone());
    let spec = if req.spec.is_some() || viz != cur.viz {
        clean_widget(&mut ctx, &viz, req.spec.as_ref().unwrap_or(&cur.spec)).await?
    } else {
        cur.spec.clone()
    };
    let (width, height) = (req.width.unwrap_or(cur.width), req.height.unwrap_or(cur.height));
    check_size(width, height)?;
    let n = sqlx::query(
        "UPDATE dashboard_widgets SET title = $3, viz = $4, spec = $5, width = $6, height = $7
          WHERE id = $1 AND version = $2",
    )
    .bind(wid)
    .bind(req.version)
    .bind(&title)
    .bind(&viz)
    .bind(&spec)
    .bind(width)
    .bind(height)
    .execute(ctx.tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(stale());
    }
    let mut changes = Map::new();
    diff(&mut changes, "title", json!(cur.title), json!(title));
    diff(&mut changes, "viz", json!(cur.viz), json!(viz));
    if spec != cur.spec {
        changes.insert("spec".into(), json!("changed"));
    }
    if !changes.is_empty() {
        changes.insert("widget".into(), json!(wid));
        ctx.audit(&meta, "analytics.widget.updated", "dashboard", id, Value::Object(changes)).await?;
    }
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[utoipa::path(delete, path = "/api/v1/dashboards/{id}/widgets/{widget_id}", tag = "analytics", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path, description = "Dashboard"),
        ("widget_id" = Uuid, Path, description = "Widget")),
    responses((status = 200, body = DashboardDetail), (status = 403), (status = 404)))]
pub async fn delete_widget(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path((id, wid)): Path<(Uuid, Uuid)>,
) -> AppResult<Json<DashboardDetail>> {
    ctx.principal.require(&ANALYTICS_DASHBOARDS_VIEW)?;
    load_editable(&mut ctx, id).await?;
    let title: Option<String> =
        sqlx::query_scalar("DELETE FROM dashboard_widgets WHERE id = $1 AND dashboard_id = $2 RETURNING title")
            .bind(wid)
            .bind(id)
            .fetch_optional(ctx.tx.conn())
            .await?;
    let title = title.ok_or(AppError::NotFound)?;
    ctx.audit(&meta, "analytics.widget.removed", "dashboard", id, json!({ "widget": wid, "title": title })).await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct LayoutItem {
    pub id: Uuid,
    pub width: i16,
    pub height: i16,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct Layout {
    /// Every widget of the dashboard, in display order.
    pub widgets: Vec<LayoutItem>,
    pub version: i32,
}

/// Reorder and resize widgets in one go.
#[utoipa::path(put, path = "/api/v1/dashboards/{id}/layout", tag = "analytics", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path, description = "Dashboard")),
    request_body = Layout,
    responses((status = 200, body = DashboardDetail), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn layout(
    mut ctx: CompanyCtx,
    Path(id): Path<Uuid>,
    Json(req): Json<Layout>,
) -> AppResult<Json<DashboardDetail>> {
    ctx.principal.require(&ANALYTICS_DASHBOARDS_VIEW)?;
    let d = load_editable(&mut ctx, id).await?;
    if d.version != req.version {
        return Err(stale());
    }
    let mut ids: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM dashboard_widgets WHERE dashboard_id = $1")
        .bind(id)
        .fetch_all(ctx.tx.conn())
        .await?;
    let mut given: Vec<Uuid> = req.widgets.iter().map(|w| w.id).collect();
    ids.sort();
    given.sort();
    if ids != given {
        return Err(invalid("widgets", "must list every widget of the dashboard exactly once"));
    }
    for (i, w) in req.widgets.iter().enumerate() {
        check_size(w.width, w.height)?;
        sqlx::query("UPDATE dashboard_widgets SET position = $2, width = $3, height = $4 WHERE id = $1")
            .bind(w.id)
            .bind(i as i32)
            .bind(w.width)
            .bind(w.height)
            .execute(ctx.tx.conn())
            .await?;
    }
    // Bump the dashboard version so concurrent layout edits conflict.
    sqlx::query("UPDATE dashboards SET updated_by = $2 WHERE id = $1")
        .bind(id)
        .bind(ctx.user.user_id)
        .execute(ctx.tx.conn())
        .await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_use_known_catalog_keys() {
        for key in TEMPLATES {
            let (_, widgets) = template(key).unwrap();
            assert!(!widgets.is_empty());
            for w in widgets {
                assert!(VIZ.contains(&w.viz), "{}", w.title);
                assert!(WIDTHS.contains(&w.width));
                let spec: Spec = serde_json::from_value(w.spec.clone()).unwrap();
                let source = super::super::catalog::source(&spec.source).unwrap();
                assert!(source.measure(&spec.measure).is_some(), "{}", w.title);
                if let Some(d) = &spec.date_field {
                    assert!(source.date(d).is_some(), "{}", w.title);
                }
                for f in &spec.filters {
                    let dim = source.dim(&f.dim).unwrap_or_else(|| panic!("{}: {}", w.title, f.dim));
                    if let Some(v) = &f.value
                        && v != "me"
                    {
                        assert!(dim.values.is_empty() || dim.values.contains(&v.as_str()), "{}", w.title);
                    }
                }
                if let Some(g) = &spec.group_by {
                    assert!(super::super::GRAINS.contains(&g.as_str()) || source.dim(g).is_some(), "{}", w.title);
                }
                assert!(super::super::PRESETS.contains(&spec.range.preset.as_str()));
            }
        }
    }
}
