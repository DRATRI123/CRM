//! Request-context and security middleware.

use std::time::Instant;

use axum::{
    body::Body,
    extract::Request,
    http::{HeaderValue, header},
    middleware::Next,
    response::Response,
};
use serde_json::Value;
use tracing::Instrument;
use uuid::Uuid;

pub const REQUEST_ID_HEADER: &str = "x-request-id";

/// The request's correlation id, available to handlers as an extension.
#[derive(Debug, Clone)]
pub struct RequestId(pub String);

fn acceptable_request_id(v: &str) -> bool {
    (8..=64).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
}

/// Assigns/propagates `X-Request-Id`, opens a tracing span for the request,
/// logs completion with latency, and stamps `request_id` into JSON error
/// envelopes so users can quote it to support.
pub async fn request_context(mut req: Request, next: Next) -> Response {
    let request_id = req
        .headers()
        .get(REQUEST_ID_HEADER)
        .and_then(|v| v.to_str().ok())
        .filter(|v| acceptable_request_id(v))
        .map(str::to_owned)
        .unwrap_or_else(|| Uuid::now_v7().to_string());
    req.extensions_mut().insert(RequestId(request_id.clone()));

    let span = tracing::info_span!(
        "http_request",
        request_id = %request_id,
        method = %req.method(),
        path = %req.uri().path(),
    );
    let started = Instant::now();
    let method = req.method().clone();
    let response = next.run(req).instrument(span.clone()).await;

    let status = response.status();
    let route = response.extensions().get::<super::metrics::RouteLabel>().map(|r| r.0.clone());
    super::metrics::record(method.as_str(), route.as_deref(), status, started.elapsed());
    let mut response = if status.is_client_error() || status.is_server_error() {
        stamp_error_envelope(response, &request_id).await
    } else {
        response
    };
    if let Ok(v) = HeaderValue::from_str(&request_id) {
        response.headers_mut().insert(REQUEST_ID_HEADER, v);
    }
    span.in_scope(|| {
        tracing::info!(status = status.as_u16(), latency_ms = started.elapsed().as_millis() as u64, "request completed")
    });
    response
}

async fn stamp_error_envelope(response: Response, request_id: &str) -> Response {
    let is_json = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.starts_with("application/json"));
    if !is_json {
        return response;
    }
    let (mut parts, body) = response.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, 64 * 1024).await else {
        return Response::from_parts(parts, Body::empty());
    };
    let body = match serde_json::from_slice::<Value>(&bytes) {
        Ok(mut v) => {
            if let Some(err) = v.get_mut("error").and_then(Value::as_object_mut) {
                err.insert("request_id".into(), Value::String(request_id.to_owned()));
            }
            serde_json::to_vec(&v).unwrap_or_else(|_| bytes.to_vec())
        }
        Err(_) => bytes.to_vec(),
    };
    parts.headers.remove(header::CONTENT_LENGTH);
    Response::from_parts(parts, Body::from(body))
}

/// Conservative security headers for an API that only serves JSON.
pub async fn security_headers(req: Request, next: Next) -> Response {
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    h.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    h.insert("x-frame-options", HeaderValue::from_static("DENY"));
    h.insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    // A handler may set a policy of its own (file downloads add `sandbox`).
    h.entry("content-security-policy")
        .or_insert(HeaderValue::from_static("default-src 'none'; frame-ancestors 'none'"));
    h.entry("cache-control").or_insert(HeaderValue::from_static("no-store"));
    res
}

#[cfg(test)]
mod tests {
    use super::acceptable_request_id;

    #[test]
    fn request_id_validation() {
        assert!(acceptable_request_id("01890a5d-ac96-774b-bcce-b302099a8057"));
        assert!(!acceptable_request_id("short"));
        assert!(!acceptable_request_id("has spaces in it ok"));
        assert!(!acceptable_request_id(&"a".repeat(65)));
        assert!(!acceptable_request_id("evil\nlog-injection"));
    }
}
