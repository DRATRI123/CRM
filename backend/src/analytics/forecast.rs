//! Forecasts: monthly history from the analytics engine, projected forward by
//! the intelligence service (signed internal call).

use std::{sync::OnceLock, time::Duration as StdDuration};

use axum::{Json, extract::State};
use chrono::{Datelike, NaiveDate};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;

use super::{Point, Spec, catalog::Kind, run};
use crate::{
    AppState,
    auth::invalid,
    company::CompanyCtx,
    error::{AppError, AppResult},
    internal_auth,
};

fn client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .connect_timeout(StdDuration::from_secs(3))
            // Internal service on the private network: never via an outbound proxy.
            .no_proxy()
            .build()
            .expect("HTTP client")
    })
}

/// POST a signed JSON request to the intelligence service.
pub async fn call(state: &AppState, path: &str, body: &Value) -> AppResult<Value> {
    call_with_timeout(state, path, body, StdDuration::from_secs(15)).await
}

/// [`call`] with its own time limit (the assistant can take a minute or two).
pub async fn call_with_timeout(state: &AppState, path: &str, body: &Value, timeout: StdDuration) -> AppResult<Value> {
    let Some(cfg) = state.config.intelligence.as_ref() else {
        return Err(AppError::Unavailable("the intelligence service is not configured".into()));
    };
    let bytes = serde_json::to_vec(body).map_err(|e| AppError::Internal(e.into()))?;
    let ts = chrono::Utc::now().timestamp();
    let sig = internal_auth::sign(&cfg.secret, ts, "POST", path, &bytes);
    let mut req = client()
        .post(format!("{}{path}", cfg.url))
        .timeout(timeout)
        .header("content-type", "application/json")
        .header(internal_auth::TIMESTAMP_HEADER, ts.to_string())
        .header(internal_auth::SIGNATURE_HEADER, sig);
    // An AI key saved in the app travels only on these signed internal calls.
    if let Some(key) = state.anthropic_key() {
        req = req.header("x-anthropic-api-key", key);
    }
    let res = req.body(bytes).send().await.map_err(|e| {
        tracing::warn!(error = %e, "intelligence service unreachable");
        AppError::Unavailable("the intelligence service is unreachable".into())
    })?;
    let status = res.status();
    if !status.is_success() {
        tracing::warn!(%status, path, "intelligence service error");
        return Err(AppError::Unavailable(format!("the intelligence service answered {status}")));
    }
    res.json().await.map_err(|e| AppError::Internal(anyhow::anyhow!("intelligence response: {e}")))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ForecastRequest {
    /// A spec grouped by month; its range is the history (complete months only).
    pub spec: Spec,
    /// Months to project (1–12, default 3).
    pub horizon: Option<u32>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ForecastPoint {
    /// First day of the month.
    pub key: NaiveDate,
    pub value: f64,
    pub lower: f64,
    pub upper: f64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Forecast {
    pub kind: Kind,
    pub currency: Option<String>,
    pub history: Vec<Point>,
    pub forecast: Vec<ForecastPoint>,
    /// Method the service chose, e.g. `holt_damped`.
    pub method: String,
    /// Mean absolute percentage error of one-step-ahead fits on the history, when defined.
    pub mape: Option<f64>,
}

#[derive(Deserialize)]
struct ServiceAnswer {
    method: String,
    mape: Option<f64>,
    points: Vec<ServicePoint>,
}

#[derive(Deserialize)]
struct ServicePoint {
    value: f64,
    lower: f64,
    upper: f64,
}

fn next_month(d: NaiveDate) -> NaiveDate {
    let (y, m) = if d.month() == 12 { (d.year() + 1, 1) } else { (d.year(), d.month() + 1) };
    NaiveDate::from_ymd_opt(y, m, 1).unwrap_or(d)
}

/// Project a monthly measure forward.
#[utoipa::path(post, path = "/api/v1/analytics/forecast", tag = "analytics", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    request_body = ForecastRequest,
    responses((status = 200, body = Forecast), (status = 403), (status = 422),
        (status = 503, description = "Forecasting service not configured or unreachable")))]
pub async fn forecast(
    State(state): State<AppState>,
    mut ctx: CompanyCtx,
    Json(req): Json<ForecastRequest>,
) -> AppResult<Json<Forecast>> {
    if req.spec.group_by.as_deref() != Some("month") {
        return Err(invalid("group_by", "forecasts need a monthly grouping"));
    }
    let horizon = req.horizon.unwrap_or(3);
    if !(1..=12).contains(&horizon) {
        return Err(invalid("horizon", "must be between 1 and 12 months"));
    }
    let today = crate::sales::today(&mut ctx).await?;
    let q = run(&mut ctx, &req.spec).await?;
    ctx.commit().await?;
    if !matches!(q.kind, Kind::Count | Kind::Money | Kind::Number) {
        return Err(invalid("measure", "rates and averages cannot be forecast"));
    }
    // Only complete months: the running month would read as a fall.
    let this_month = today.with_day(1).unwrap_or(today);
    let history: Vec<Point> = q
        .points
        .into_iter()
        .filter(|p| p.key.as_deref().and_then(|k| k.parse::<NaiveDate>().ok()).is_some_and(|d| d < this_month))
        .collect();
    let series: Vec<f64> =
        history.iter().map(|p| p.value.as_deref().and_then(|v| v.parse().ok()).unwrap_or(0.0)).collect();
    if series.len() < 3 {
        return Err(invalid("range", "at least three complete months of history are needed"));
    }
    let answer: ServiceAnswer = serde_json::from_value(
        call(&state, "/internal/v1/forecast", &json!({ "series": series, "horizon": horizon })).await?,
    )
    .map_err(|e| AppError::Internal(anyhow::anyhow!("forecast response: {e}")))?;
    let last = history.last().and_then(|p| p.key.as_deref()).and_then(|k| k.parse().ok()).unwrap_or(this_month);
    let mut month = last;
    let forecast = answer
        .points
        .into_iter()
        .map(|p| {
            month = next_month(month);
            ForecastPoint { key: month, value: p.value, lower: p.lower, upper: p.upper }
        })
        .collect();
    Ok(Json(Forecast {
        kind: q.kind,
        currency: q.currency,
        history,
        forecast,
        method: answer.method,
        mape: answer.mape,
    }))
}
