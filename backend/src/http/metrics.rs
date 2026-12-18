//! Prometheus metrics in the text exposition format, without a metrics crate:
//! request counts and latency per route template, plus database pool and
//! background queue gauges read at scrape time.
//!
//! `/metrics` needs `Authorization: Bearer $METRICS_TOKEN`; without a token it
//! is open in development and absent in production.

use std::{
    collections::BTreeMap,
    fmt::Write as _,
    sync::{Mutex, OnceLock},
    time::Duration,
};

use axum::{
    extract::{MatchedPath, Request, State},
    http::{HeaderMap, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};

use crate::{AppState, auth::bearer, config::Environment};

/// Upper bounds of the latency histogram, in seconds.
const BUCKETS: [f64; 12] = [0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 30.0];

#[derive(Default)]
struct Histogram {
    counts: [u64; BUCKETS.len()],
    sum: f64,
    total: u64,
}

#[derive(Default)]
struct Registry {
    /// (method, route, status) → count
    requests: BTreeMap<(String, String, u16), u64>,
    /// (method, route) → latency
    latency: BTreeMap<(String, String), Histogram>,
}

fn registry() -> &'static Mutex<Registry> {
    static R: OnceLock<Mutex<Registry>> = OnceLock::new();
    R.get_or_init(Default::default)
}

/// The route template a request matched, carried on the response so the
/// outer request middleware can label its metrics without raw ids.
#[derive(Clone)]
pub struct RouteLabel(pub String);

/// `route_layer`: copies the matched route template onto the response.
pub async fn label_route(req: Request, next: Next) -> Response {
    let route = req.extensions().get::<MatchedPath>().map(|m| m.as_str().to_owned());
    let mut res = next.run(req).await;
    if let Some(r) = route {
        res.extensions_mut().insert(RouteLabel(r));
    }
    res
}

pub fn record(method: &str, route: Option<&str>, status: StatusCode, elapsed: Duration) {
    let route = route.unwrap_or("unmatched").to_owned();
    let secs = elapsed.as_secs_f64();
    let mut r = registry().lock().unwrap_or_else(|e| e.into_inner());
    *r.requests.entry((method.to_owned(), route.clone(), status.as_u16())).or_default() += 1;
    let h = r.latency.entry((method.to_owned(), route)).or_default();
    for (i, b) in BUCKETS.iter().enumerate() {
        if secs <= *b {
            h.counts[i] += 1;
        }
    }
    h.sum += secs;
    h.total += 1;
}

fn esc(v: &str) -> String {
    v.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n")
}

fn authorised(state: &AppState, headers: &HeaderMap) -> Result<(), StatusCode> {
    match state.config.metrics_token.as_deref() {
        Some(token) => {
            let given = bearer(headers).unwrap_or("");
            let same = given.len() == token.len()
                && given.bytes().zip(token.bytes()).fold(0u8, |acc, (a, b)| acc | (a ^ b)) == 0;
            if same { Ok(()) } else { Err(StatusCode::UNAUTHORIZED) }
        }
        None if state.config.environment == Environment::Production => Err(StatusCode::NOT_FOUND),
        None => Ok(()),
    }
}

pub async fn scrape(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(code) = authorised(&state, &headers) {
        return code.into_response();
    }
    let mut out = String::with_capacity(16 * 1024);
    {
        let r = registry().lock().unwrap_or_else(|e| e.into_inner());
        out.push_str("# HELP http_requests_total HTTP requests by method, route template and status.\n");
        out.push_str("# TYPE http_requests_total counter\n");
        for ((m, route, s), n) in &r.requests {
            let _ = writeln!(out, "http_requests_total{{method=\"{m}\",route=\"{}\",status=\"{s}\"}} {n}", esc(route));
        }
        out.push_str("# HELP http_request_duration_seconds Time to answer, by method and route template.\n");
        out.push_str("# TYPE http_request_duration_seconds histogram\n");
        for ((m, route), h) in &r.latency {
            let l = format!("method=\"{m}\",route=\"{}\"", esc(route));
            for (i, b) in BUCKETS.iter().enumerate() {
                let _ = writeln!(out, "http_request_duration_seconds_bucket{{{l},le=\"{b}\"}} {}", h.counts[i]);
            }
            let _ = writeln!(out, "http_request_duration_seconds_bucket{{{l},le=\"+Inf\"}} {}", h.total);
            let _ = writeln!(out, "http_request_duration_seconds_sum{{{l}}} {}", h.sum);
            let _ = writeln!(out, "http_request_duration_seconds_count{{{l}}} {}", h.total);
        }
    }
    let pool = &state.pool;
    out.push_str("# HELP db_pool_connections Database connections held by this process.\n");
    out.push_str("# TYPE db_pool_connections gauge\n");
    let _ = writeln!(out, "db_pool_connections{{state=\"open\"}} {}", pool.size());
    let _ = writeln!(out, "db_pool_connections{{state=\"idle\"}} {}", pool.num_idle());

    let queues: Result<Vec<(String, i64, f64)>, sqlx::Error> =
        sqlx::query_as("SELECT queue, depth, oldest_seconds FROM app_queue_depths()").fetch_all(pool).await;
    let up = queues.is_ok();
    out.push_str("# HELP crm_database_up 1 when the database answered this scrape.\n# TYPE crm_database_up gauge\n");
    let _ = writeln!(out, "crm_database_up {}", u8::from(up));
    if let Ok(q) = queues {
        out.push_str("# HELP crm_queue_depth Work waiting in each background queue.\n# TYPE crm_queue_depth gauge\n");
        for (name, depth, _) in &q {
            let _ = writeln!(out, "crm_queue_depth{{queue=\"{name}\"}} {depth}");
        }
        out.push_str(
            "# HELP crm_queue_oldest_seconds Age of the oldest item that is due.\n# TYPE crm_queue_oldest_seconds gauge\n",
        );
        for (name, _, age) in &q {
            let _ = writeln!(out, "crm_queue_oldest_seconds{{queue=\"{name}\"}} {age}");
        }
    }
    ([(header::CONTENT_TYPE, "text/plain; version=0.0.4; charset=utf-8")], out).into_response()
}
