//! Authentication flows end to end: router → handlers → PostgreSQL (RLS).

mod common;

use axum::http::{Method, StatusCode};
use common::Req;
use serde_json::json;

const PW: &str = "Saffron-Ledger-24";

#[tokio::test]
async fn register_then_me() {
    let Some(app) = common::app().await else { return };
    let (email, access, _) = app.signup(PW).await;
    let me = app.get("/api/v1/me", &access).await;
    assert_eq!(me.status, StatusCode::OK);
    assert_eq!(me.body["user"]["email"], email);
    assert_eq!(me.body["companies"], json!([]));
    assert!(me.body["user"].get("password_hash").is_none());

    // Duplicate and weak passwords are rejected.
    let dup = app.post("/api/v1/auth/register", json!({"email": email, "full_name": "X", "password": PW}), None).await;
    assert_eq!(dup.status, StatusCode::CONFLICT);
    let weak = app
        .post(
            "/api/v1/auth/register",
            json!({"email": "weak@example.test", "full_name": "X", "password": "short"}),
            None,
        )
        .await;
    assert_eq!(weak.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(weak.body["error"]["details"]["password"].is_string());
}

#[tokio::test]
async fn protected_endpoints_require_a_valid_token() {
    let Some(app) = common::app().await else { return };
    assert_eq!(app.call(Method::GET, "/api/v1/me", None, Req::default()).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(app.get("/api/v1/me", "not-a-jwt").await.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn login_errors_do_not_reveal_which_emails_exist() {
    let Some(app) = common::app().await else { return };
    let (email, _, _) = app.signup(PW).await;
    let wrong = app.post("/api/v1/auth/login", json!({"email": email, "password": "Wrong-password-1"}), None).await;
    let unknown = app
        .post("/api/v1/auth/login", json!({"email": "nobody@example.test", "password": "Wrong-password-1"}), None)
        .await;
    assert_eq!(wrong.status, StatusCode::UNAUTHORIZED);
    assert_eq!(unknown.status, StatusCode::UNAUTHORIZED);
    assert_eq!(wrong.body["error"]["message"], unknown.body["error"]["message"]);

    let ok = app.post("/api/v1/auth/login", json!({"email": email.to_uppercase(), "password": PW}), None).await;
    assert_eq!(ok.status, StatusCode::OK);
    assert_eq!(ok.body["status"], "authenticated");
    let history = app.get("/api/v1/me/login-history", ok.body["access_token"].as_str().unwrap()).await;
    let events = history.body["data"].as_array().unwrap();
    assert!(events.iter().any(|e| e["success"] == false && e["failure_reason"] == "bad_credentials"));
}

#[tokio::test]
async fn account_locks_after_repeated_failures() {
    let Some(app) = common::app().await else { return };
    let (email, _, _) = app.signup(PW).await;
    for _ in 0..5 {
        app.post("/api/v1/auth/login", json!({"email": email, "password": "Wrong-password-1"}), None).await;
    }
    let r = app.post("/api/v1/auth/login", json!({"email": email, "password": PW}), None).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "correct password must not unlock a locked account");
}

#[tokio::test]
async fn refresh_rotates_and_reuse_revokes_the_session() {
    let Some(app) = common::app().await else { return };
    let (_, access, cookie1) = app.signup(PW).await;

    // CSRF header is mandatory on cookie-authenticated endpoints.
    let no_csrf = app
        .call(Method::POST, "/api/v1/auth/refresh", None, Req { cookie: Some(&cookie1), ..Default::default() })
        .await;
    assert_eq!(no_csrf.status, StatusCode::FORBIDDEN);

    let r = app
        .call(
            Method::POST,
            "/api/v1/auth/refresh",
            None,
            Req { cookie: Some(&cookie1), csrf: true, ..Default::default() },
        )
        .await;
    assert_eq!(r.status, StatusCode::OK);
    let cookie2 = r.refresh_cookie().unwrap();
    assert_ne!(cookie1, cookie2);
    let access2 = r.body["access_token"].as_str().unwrap().to_owned();
    assert_eq!(app.get("/api/v1/me", &access2).await.status, StatusCode::OK);

    // Replaying the old token = theft: the whole session dies.
    let replay = app
        .call(
            Method::POST,
            "/api/v1/auth/refresh",
            None,
            Req { cookie: Some(&cookie1), csrf: true, ..Default::default() },
        )
        .await;
    assert_eq!(replay.status, StatusCode::UNAUTHORIZED);
    let after = app
        .call(
            Method::POST,
            "/api/v1/auth/refresh",
            None,
            Req { cookie: Some(&cookie2), csrf: true, ..Default::default() },
        )
        .await;
    assert_eq!(after.status, StatusCode::UNAUTHORIZED);
    assert_eq!(app.get("/api/v1/me", &access).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(app.get("/api/v1/me", &access2).await.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn logout_ends_the_session_immediately() {
    let Some(app) = common::app().await else { return };
    let (_, access, cookie) = app.signup(PW).await;
    let r = app
        .call(
            Method::POST,
            "/api/v1/auth/logout",
            None,
            Req { cookie: Some(&cookie), csrf: true, ..Default::default() },
        )
        .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert!(r.refresh_cookie().is_none(), "cookie must be cleared");
    assert_eq!(app.get("/api/v1/me", &access).await.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn password_change_signs_out_other_devices() {
    let Some(app) = common::app().await else { return };
    let (email, a, _) = app.signup(PW).await;
    let b = app.post("/api/v1/auth/login", json!({"email": email, "password": PW}), None).await;
    let b = b.body["access_token"].as_str().unwrap().to_owned();
    let sessions = app.get("/api/v1/me/sessions", &a).await;
    assert_eq!(sessions.body["data"].as_array().unwrap().len(), 2);

    let bad = app
        .post(
            "/api/v1/me/password",
            json!({"current_password": "nope-nope-1", "new_password": "Another-Strong-77"}),
            Some(&a),
        )
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
    let ok = app
        .post("/api/v1/me/password", json!({"current_password": PW, "new_password": "Another-Strong-77"}), Some(&a))
        .await;
    assert_eq!(ok.status, StatusCode::NO_CONTENT);
    assert_eq!(app.get("/api/v1/me", &a).await.status, StatusCode::OK);
    assert_eq!(app.get("/api/v1/me", &b).await.status, StatusCode::UNAUTHORIZED);
    let login = app.post("/api/v1/auth/login", json!({"email": email, "password": "Another-Strong-77"}), None).await;
    assert_eq!(login.status, StatusCode::OK);
}

#[tokio::test]
async fn forgot_and_reset_password() {
    let Some(app) = common::app().await else { return };
    let (email, access, _) = app.signup(PW).await;

    let unknown = app.post("/api/v1/auth/password/forgot", json!({"email": "ghost@example.test"}), None).await;
    assert_eq!(unknown.status, StatusCode::ACCEPTED);
    assert!(app.outbox.lock().unwrap().iter().all(|m| m.to != "ghost@example.test"));

    let r = app.post("/api/v1/auth/password/forgot", json!({"email": email}), None).await;
    assert_eq!(r.status, StatusCode::ACCEPTED);
    let mail = app.outbox.lock().unwrap().iter().rev().find(|m| m.to == email).cloned().expect("reset mail");
    let token = mail.body.split("token=").nth(1).unwrap().split_whitespace().next().unwrap().to_owned();

    let weak = app.post("/api/v1/auth/password/reset", json!({"token": token, "new_password": "short"}), None).await;
    assert_eq!(weak.status, StatusCode::UNPROCESSABLE_ENTITY);
    let ok = app
        .post("/api/v1/auth/password/reset", json!({"token": token, "new_password": "Fresh-Start-2026"}), None)
        .await;
    assert_eq!(ok.status, StatusCode::NO_CONTENT);
    let again = app
        .post("/api/v1/auth/password/reset", json!({"token": token, "new_password": "Fresh-Start-2027"}), None)
        .await;
    assert_eq!(again.status, StatusCode::BAD_REQUEST, "reset links are single-use");

    assert_eq!(app.get("/api/v1/me", &access).await.status, StatusCode::UNAUTHORIZED, "old sessions revoked");
    let old = app.post("/api/v1/auth/login", json!({"email": email, "password": PW}), None).await;
    assert_eq!(old.status, StatusCode::UNAUTHORIZED);
    let new = app.post("/api/v1/auth/login", json!({"email": email, "password": "Fresh-Start-2026"}), None).await;
    assert_eq!(new.status, StatusCode::OK);
}

fn code_at(secret_b32: &str, step: u64) -> String {
    let secret = totp_rs::Secret::Encoded(secret_b32.to_owned()).to_bytes().unwrap();
    totp_rs::TOTP::new(totp_rs::Algorithm::SHA1, 6, 1, 30, secret, None, String::new()).unwrap().generate(step * 30)
}

#[tokio::test]
async fn totp_mfa_enrolment_login_and_recovery() {
    let Some(app) = common::app().await else { return };
    let (email, access, _) = app.signup(PW).await;
    let step = chrono::Utc::now().timestamp() as u64 / 30;

    let setup = app.post("/api/v1/auth/mfa/totp/setup", json!({}), Some(&access)).await;
    assert_eq!(setup.status, StatusCode::OK);
    let secret = setup.body["secret"].as_str().unwrap().to_owned();
    assert!(setup.body["otpauth_url"].as_str().unwrap().starts_with("otpauth://totp/"));
    assert!(!setup.body["qr_png_base64"].as_str().unwrap().is_empty());

    let wrong = app.post("/api/v1/auth/mfa/totp/confirm", json!({"code": "000000"}), Some(&access)).await;
    assert_eq!(wrong.status, StatusCode::UNPROCESSABLE_ENTITY);
    let confirm =
        app.post("/api/v1/auth/mfa/totp/confirm", json!({"code": code_at(&secret, step)}), Some(&access)).await;
    assert_eq!(confirm.status, StatusCode::OK, "{:?}", confirm.body);
    let recovery: Vec<String> =
        confirm.body["recovery_codes"].as_array().unwrap().iter().map(|c| c.as_str().unwrap().to_owned()).collect();
    assert_eq!(recovery.len(), 10);

    // Password alone is no longer enough.
    let login = app.post("/api/v1/auth/login", json!({"email": email, "password": PW}), None).await;
    assert_eq!(login.body["status"], "mfa_required");
    assert!(login.body.get("access_token").is_none());
    let mfa_token = login.body["mfa_token"].as_str().unwrap().to_owned();
    // The MFA challenge token cannot be used as an access token.
    assert_eq!(app.get("/api/v1/me", &mfa_token).await.status, StatusCode::UNAUTHORIZED);

    // The code already used for confirmation cannot be replayed.
    let replay =
        app.post("/api/v1/auth/login/mfa", json!({"mfa_token": mfa_token, "code": code_at(&secret, step)}), None).await;
    assert_eq!(replay.status, StatusCode::UNAUTHORIZED);
    let next = app
        .post("/api/v1/auth/login/mfa", json!({"mfa_token": mfa_token, "code": code_at(&secret, step + 1)}), None)
        .await;
    assert_eq!(next.status, StatusCode::OK, "{:?}", next.body);
    assert_eq!(next.body["user"]["mfa_enabled"], true);

    // Recovery codes work exactly once, in any case/format.
    let login = app.post("/api/v1/auth/login", json!({"email": email, "password": PW}), None).await;
    let mfa_token = login.body["mfa_token"].as_str().unwrap().to_owned();
    let rc = recovery[0].to_uppercase();
    let ok = app.post("/api/v1/auth/login/mfa", json!({"mfa_token": mfa_token, "code": rc}), None).await;
    assert_eq!(ok.status, StatusCode::OK);
    let reused = app.post("/api/v1/auth/login/mfa", json!({"mfa_token": mfa_token, "code": recovery[0]}), None).await;
    assert_eq!(reused.status, StatusCode::UNAUTHORIZED);

    // Disabling requires password + a valid second factor.
    let bad = app.post("/api/v1/auth/mfa/totp/disable", json!({"password": PW, "code": "123456"}), Some(&access)).await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
    let off =
        app.post("/api/v1/auth/mfa/totp/disable", json!({"password": PW, "code": recovery[1]}), Some(&access)).await;
    assert_eq!(off.status, StatusCode::NO_CONTENT);
    let login = app.post("/api/v1/auth/login", json!({"email": email, "password": PW}), None).await;
    assert_eq!(login.body["status"], "authenticated");
}

#[tokio::test]
async fn sessions_can_be_listed_and_revoked() {
    let Some(app) = common::app().await else { return };
    let (email, a, _) = app.signup(PW).await;
    let b = app.post("/api/v1/auth/login", json!({"email": email, "password": PW}), None).await;
    let b = b.body["access_token"].as_str().unwrap().to_owned();
    let c = app.post("/api/v1/auth/login", json!({"email": email, "password": PW}), None).await;
    let c = c.body["access_token"].as_str().unwrap().to_owned();

    let list = app.get("/api/v1/me/sessions", &a).await.body["data"].as_array().unwrap().clone();
    assert_eq!(list.len(), 3);
    assert_eq!(list.iter().filter(|s| s["current"] == true).count(), 1);
    let b_id = app.get("/api/v1/me/sessions", &b).await.body["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["current"] == true)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let del = app
        .call(
            Method::DELETE,
            &format!("/api/v1/me/sessions/{b_id}"),
            None,
            Req { bearer: Some(&a), ..Default::default() },
        )
        .await;
    assert_eq!(del.status, StatusCode::NO_CONTENT);
    assert_eq!(app.get("/api/v1/me", &b).await.status, StatusCode::UNAUTHORIZED);

    let others = app.post("/api/v1/me/sessions/revoke-others", json!({}), Some(&a)).await;
    assert_eq!(others.body["revoked"], 1);
    assert_eq!(app.get("/api/v1/me", &c).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(app.get("/api/v1/me", &a).await.status, StatusCode::OK);
}

#[tokio::test]
async fn cannot_revoke_someone_elses_session() {
    let Some(app) = common::app().await else { return };
    let (_, a, _) = app.signup(PW).await;
    let (_, b, _) = app.signup(PW).await;
    let b_session = app.get("/api/v1/me/sessions", &b).await.body["data"][0]["id"].as_str().unwrap().to_owned();
    let r = app
        .call(
            Method::DELETE,
            &format!("/api/v1/me/sessions/{b_session}"),
            None,
            Req { bearer: Some(&a), ..Default::default() },
        )
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(app.get("/api/v1/me", &b).await.status, StatusCode::OK);
}

#[tokio::test]
async fn profile_update_and_validation() {
    let Some(app) = common::app().await else { return };
    let (_, a, _) = app.signup(PW).await;
    let r = app
        .call(
            Method::PATCH,
            "/api/v1/me",
            Some(json!({"full_name": "Priya Patel", "locale": "gu", "timezone": "Asia/Kolkata", "phone": "+91 98765 43210"})),
            Req { bearer: Some(&a), ..Default::default() },
        )
        .await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["full_name"], "Priya Patel");
    assert_eq!(r.body["locale"], "gu");
    let bad = app
        .call(
            Method::PATCH,
            "/api/v1/me",
            Some(json!({"locale": "fr"})),
            Req { bearer: Some(&a), ..Default::default() },
        )
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn login_is_rate_limited() {
    let Some(app) = common::app().await else { return };
    let email = "flood@example.test";
    let mut last = StatusCode::OK;
    for _ in 0..12 {
        last =
            app.post("/api/v1/auth/login", json!({"email": email, "password": "Wrong-password-1"}), None).await.status;
    }
    assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);
}
