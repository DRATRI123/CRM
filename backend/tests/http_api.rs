//! End-to-end tests of the HTTP router (no network; tower::oneshot).

mod common;

use std::sync::Arc;

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use crm_api::{AppState, config::Config, router};
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;

async fn app() -> Option<axum::Router> {
    let db = common::setup().await?;
    // SAFETY: tests set env before building config; values are test-only.
    unsafe {
        std::env::set_var("DATABASE_URL", std::env::var("TEST_DATABASE_URL").unwrap());
        std::env::set_var("APP_ENV", "test");
    }
    let config = Config::from_env().unwrap();
    Some(router(AppState { pool: db.app, config: Arc::new(config) }))
}

async fn get(app: axum::Router, uri: &str, request_id: Option<&str>) -> (StatusCode, axum::http::HeaderMap, Value) {
    let mut req = Request::get(uri);
    if let Some(id) = request_id {
        req = req.header("x-request-id", id);
    }
    let res = app.oneshot(req.body(Body::empty()).unwrap()).await.unwrap();
    let (parts, body) = res.into_parts();
    let bytes = body.collect().await.unwrap().to_bytes();
    let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (parts.status, parts.headers, json)
}

#[tokio::test]
async fn health_endpoints() {
    let Some(app) = app().await else { return };
    let (s, _, body) = get(app.clone(), "/health/live", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(body["status"], "ok");
    let (s, _, body) = get(app, "/health/ready", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(body["database"], "ok");
}

#[tokio::test]
async fn unknown_route_returns_error_envelope_with_request_id() {
    let Some(app) = app().await else { return };
    let rid = "test-req-0001";
    let (s, headers, body) = get(app, "/api/v1/does-not-exist", Some(rid)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "not_found");
    assert_eq!(body["error"]["request_id"], rid);
    assert_eq!(headers["x-request-id"], rid);
    assert_eq!(headers["x-content-type-options"], "nosniff");
}

#[tokio::test]
async fn invalid_request_id_is_replaced() {
    let Some(app) = app().await else { return };
    let (_, headers, _) = get(app, "/health/live", Some("bad id")).await;
    let id = headers["x-request-id"].to_str().unwrap();
    assert_ne!(id, "bad id");
    assert!(uuid::Uuid::parse_str(id).is_ok());
}

#[tokio::test]
async fn meta_permissions_and_openapi() {
    let Some(app) = app().await else { return };
    let (s, _, meta) = get(app.clone(), "/api/v1/meta", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(meta["api_version"], "v1");

    let (_, _, perms) = get(app.clone(), "/api/v1/permissions", None).await;
    let keys: Vec<&str> = perms["data"].as_array().unwrap().iter().map(|p| p["key"].as_str().unwrap()).collect();
    assert!(keys.contains(&"company.members.assign"));

    let (s, _, spec) = get(app, "/api/openapi.json", None).await;
    assert_eq!(s, StatusCode::OK);
    assert!(spec["paths"]["/health/ready"].is_object());
    assert!(spec["components"]["schemas"]["ErrorEnvelope"].is_object());
}
