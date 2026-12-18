//! `Idempotency-Key` for writes: a client that retries a POST/PUT/PATCH/DELETE
//! after a timeout or a dropped connection with the same key and body gets the
//! first answer back (`Idempotent-Replayed: true`) instead of creating the
//! record twice. Keys are per caller (person or API key) and kept for 24
//! hours. Same key with a different request → 422; while the first is still
//! running → 409. Server errors are not remembered, so a retry runs again.

use axum::{
    body::{Body, to_bytes},
    extract::{Request, State},
    http::{HeaderValue, Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use sha2::{Digest, Sha256};

use crate::{
    AppState,
    auth::{ApiKeyGrant, bearer, jwt},
    error::AppError,
};

pub const HEADER: &str = "idempotency-key";
pub const REPLAYED: &str = "idempotent-replayed";
/// Responses larger than this are not kept (a retry then runs again).
const MAX_STORED_RESPONSE: usize = 1024 * 1024;

fn valid_key(k: &str) -> bool {
    (1..=255).contains(&k.len()) && k.bytes().all(|b| b.is_ascii_graphic())
}

/// Who the key belongs to; None when the caller is not authenticated (the
/// handler then refuses the request anyway).
fn scope(req: &Request, state: &AppState) -> Option<String> {
    if let Some(g) = req.extensions().get::<ApiKeyGrant>() {
        return Some(format!("key:{}", g.key_id));
    }
    let token = bearer(req.headers())?;
    let claims = jwt::verify(&state.config.auth.jwt_secret, token, jwt::TokenKind::Access)?;
    Some(format!("user:{}", claims.sub))
}

fn remembered(status: StatusCode) -> bool {
    !(status.is_server_error()
        || matches!(
            status,
            StatusCode::UNAUTHORIZED
                | StatusCode::REQUEST_TIMEOUT
                | StatusCode::CONFLICT
                | StatusCode::TOO_MANY_REQUESTS
        ))
}

/// `(state, status_code, content_type, response_body)` from `app_idempotency_begin`.
type Begun = (String, Option<i32>, Option<String>, Option<Vec<u8>>);

pub async fn layer(State(state): State<AppState>, req: Request, next: Next) -> Response {
    let writes = matches!(*req.method(), Method::POST | Method::PUT | Method::PATCH | Method::DELETE);
    let Some(key) = req.headers().get(HEADER).and_then(|v| v.to_str().ok()).map(str::to_owned) else {
        return next.run(req).await;
    };
    if !writes {
        return next.run(req).await;
    }
    if !valid_key(&key) {
        return AppError::BadRequest("Idempotency-Key must be 1-255 visible ASCII characters".into()).into_response();
    }
    let Some(scope) = scope(&req, &state) else { return next.run(req).await };

    // The request body is hashed, so it is read here (bounded by the largest
    // body any route accepts) and handed on unchanged.
    let (parts, body) = req.into_parts();
    let limit = state.config.max_upload_bytes.max(state.config.max_body_bytes);
    let Ok(bytes) = to_bytes(body, limit).await else {
        return (StatusCode::PAYLOAD_TOO_LARGE, "request body too large").into_response();
    };
    let mut h = Sha256::new();
    h.update(parts.method.as_str());
    h.update([0]);
    h.update(parts.uri.path_and_query().map(|p| p.as_str()).unwrap_or(""));
    h.update([0]);
    h.update(parts.headers.get("x-company-id").map(|v| v.as_bytes()).unwrap_or(b""));
    h.update([0]);
    h.update(&bytes);
    let hash = hex::encode(h.finalize());

    let begun: Result<Begun, sqlx::Error> = sqlx::query_as("SELECT * FROM app_idempotency_begin($1, $2, $3)")
        .bind(&scope)
        .bind(&key)
        .bind(&hash)
        .fetch_one(&state.pool)
        .await;
    let (status, ctype, stored) = match begun {
        Err(e) => return AppError::from(e).into_response(),
        Ok((s, ..)) if s == "mismatch" => {
            return AppError::Validation(serde_json::json!({
                "idempotency_key": "was already used for a different request; use a new key"
            }))
            .into_response();
        }
        Ok((s, ..)) if s == "running" => {
            return AppError::Conflict(
                "a request with this Idempotency-Key is still being processed; retry shortly".into(),
            )
            .into_response();
        }
        Ok((s, status, ctype, body)) if s == "replay" => (status, ctype, body),
        Ok(_) => (None, None, None),
    };
    if let Some(code) = status {
        let mut res = Response::new(Body::from(stored.unwrap_or_default()));
        *res.status_mut() = StatusCode::from_u16(code as u16).unwrap_or(StatusCode::OK);
        if let Some(ct) = ctype.and_then(|c| HeaderValue::from_str(&c).ok()) {
            res.headers_mut().insert(header::CONTENT_TYPE, ct);
        }
        res.headers_mut().insert(REPLAYED, HeaderValue::from_static("true"));
        return res;
    }

    let response = next.run(Request::from_parts(parts, Body::from(bytes))).await;
    let status = response.status();
    let forget = || async {
        let _ = sqlx::query("SELECT app_idempotency_abort($1, $2)").bind(&scope).bind(&key).execute(&state.pool).await;
    };
    if !remembered(status) {
        forget().await;
        return response;
    }
    let (parts, body) = response.into_parts();
    let bytes = match to_bytes(body, MAX_STORED_RESPONSE).await {
        Ok(b) => b,
        Err(_) => {
            // Too large to keep; the stream is spent, so say so plainly.
            forget().await;
            return AppError::Internal(anyhow::anyhow!("response too large to replay")).into_response();
        }
    };
    let ctype = parts.headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).map(str::to_owned);
    let saved = sqlx::query("SELECT app_idempotency_finish($1, $2, $3, $4, $5)")
        .bind(&scope)
        .bind(&key)
        .bind(status.as_u16() as i32)
        .bind(ctype)
        .bind(bytes.as_ref())
        .execute(&state.pool)
        .await;
    if let Err(e) = saved {
        tracing::warn!(error = %e, "could not store an idempotent response");
    }
    Response::from_parts(parts, Body::from(bytes))
}
