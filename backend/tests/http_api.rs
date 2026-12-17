//! End-to-end tests of the HTTP router (no network; tower::oneshot).

mod common;

use axum::http::{Method, StatusCode};
use common::Req;

#[tokio::test]
async fn health_endpoints() {
    let Some(app) = common::app().await else { return };
    let r = app.call(Method::GET, "/health/live", None, Req::default()).await;
    assert_eq!(r.status, StatusCode::OK);
    let r = app.call(Method::GET, "/health/ready", None, Req::default()).await;
    assert_eq!(r.body["database"], "ok");
}

#[tokio::test]
async fn unknown_route_returns_error_envelope_with_request_id() {
    let Some(app) = common::app().await else { return };
    let r = app.call(Method::GET, "/api/v1/does-not-exist", None, Req::default()).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(r.body["error"]["code"], "not_found");
    let rid = r.headers["x-request-id"].to_str().unwrap();
    assert_eq!(r.body["error"]["request_id"], rid);
    assert_eq!(r.headers["x-content-type-options"], "nosniff");
}

#[tokio::test]
async fn meta_permissions_and_openapi() {
    let Some(app) = common::app().await else { return };
    let r = app.call(Method::GET, "/api/v1/meta", None, Req::default()).await;
    assert_eq!(r.body["api_version"], "v1");
    let r = app.call(Method::GET, "/api/v1/permissions", None, Req::default()).await;
    let keys: Vec<&str> = r.body["data"].as_array().unwrap().iter().map(|p| p["key"].as_str().unwrap()).collect();
    assert!(keys.contains(&"company.members.assign"));
    let spec = app.call(Method::GET, "/api/openapi.json", None, Req::default()).await.body;
    assert!(spec["paths"]["/api/v1/auth/login"].is_object());
    assert!(spec["components"]["securitySchemes"]["bearer"].is_object());
}
