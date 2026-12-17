//! Inviting people into a company by email, and accepting invitations.

use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::{CompanyCtx, clean_optional, roles};
use crate::{
    auth::{AuthUser, invalid, normalize_email},
    authz::{
        RecordAttrs,
        catalog::{COMPANY_MEMBERS_ASSIGN, COMPANY_MEMBERS_CREATE},
    },
    crypto,
    db::{TenantContext, TenantTx},
    error::{AppError, AppResult},
    http::{AppState, client::ClientMeta},
    mail::OutgoingMail,
};

pub const INVITATION_TTL_DAYS: i32 = 7;

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct Invitation {
    pub id: Uuid,
    pub email: String,
    pub role_id: Option<Uuid>,
    pub role_name: Option<String>,
    pub branch_id: Option<Uuid>,
    pub branch_name: Option<String>,
    pub department_id: Option<Uuid>,
    pub department_name: Option<String>,
    pub job_title: Option<String>,
    /// `pending`, `accepted`, `revoked` or `expired`.
    pub status: String,
    pub invited_by_name: Option<String>,
    pub expires_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
    pub accepted_at: Option<DateTime<Utc>>,
}

const SELECT: &str = "SELECT i.id, i.email, i.role_id, r.name AS role_name, i.branch_id, b.name AS branch_name,
        i.department_id, d.name AS department_name, i.job_title,
        CASE WHEN i.status = 'pending' AND i.expires_at <= now() THEN 'expired' ELSE i.status END AS status,
        u.full_name AS invited_by_name, i.expires_at, i.created_at, i.accepted_at
   FROM company_invitations i
   LEFT JOIN roles r ON r.id = i.role_id
   LEFT JOIN branches b ON b.id = i.branch_id
   LEFT JOIN departments d ON d.id = i.department_id
   LEFT JOIN users u ON u.id = i.invited_by";

/// Invitations of the active company, newest first (the last 200).
#[utoipa::path(get, path = "/api/v1/invitations", tag = "organisation", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 200, body = Vec<Invitation>), (status = 403)))]
pub async fn list(mut ctx: CompanyCtx) -> AppResult<Json<Vec<Invitation>>> {
    ctx.principal.require(&COMPANY_MEMBERS_CREATE)?;
    let filter = ctx.principal.decide(&COMPANY_MEMBERS_CREATE).scope_filter(&ctx.principal);
    let rows = sqlx::query_as(&format!(
        "{SELECT} WHERE app_scope_permits($1, NULL, i.branch_id, i.department_id)
          ORDER BY i.created_at DESC LIMIT 200"
    ))
    .bind(filter)
    .fetch_all(ctx.tx.conn())
    .await?;
    ctx.commit().await?;
    Ok(Json(rows))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateInvitation {
    pub email: String,
    /// Role given on acceptance. Needs `company.members.assign` and must be assignable by you.
    pub role_id: Option<Uuid>,
    pub branch_id: Option<Uuid>,
    pub department_id: Option<Uuid>,
    pub job_title: Option<String>,
}

/// Invite someone by email. Re-inviting an address replaces its pending invitation.
#[utoipa::path(post, path = "/api/v1/invitations", tag = "organisation", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    request_body = CreateInvitation,
    responses((status = 201, body = Invitation), (status = 403), (status = 409), (status = 422), (status = 429)))]
pub async fn create(
    State(state): State<AppState>,
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Json(req): Json<CreateInvitation>,
) -> AppResult<(StatusCode, Json<Invitation>)> {
    ctx.principal.require(&COMPANY_MEMBERS_CREATE)?;
    let email = normalize_email(&req.email)?;
    let job_title = match &req.job_title {
        Some(v) => clean_optional("job_title", v, 120)?,
        None => None,
    };
    // Where the invitee will land must be within the inviter's reach.
    ctx.principal.require_for(
        &COMPANY_MEMBERS_CREATE,
        &RecordAttrs { owner_user_id: None, branch_id: req.branch_id, department_id: req.department_id },
    )?;
    state
        .limiter
        .hit(&format!("invite:company:{}", ctx.company_id()), 100, std::time::Duration::from_secs(3600))
        .await?;

    let (branch_ok, dept_ok, role_ok): (bool, bool, bool) = sqlx::query_as(
        "SELECT $1::uuid IS NULL OR EXISTS (SELECT 1 FROM branches WHERE id = $1 AND deleted_at IS NULL),
                $2::uuid IS NULL OR EXISTS (SELECT 1 FROM departments WHERE id = $2 AND deleted_at IS NULL),
                $3::uuid IS NULL OR EXISTS (SELECT 1 FROM roles WHERE id = $3)",
    )
    .bind(req.branch_id)
    .bind(req.department_id)
    .bind(req.role_id)
    .fetch_one(ctx.tx.conn())
    .await?;
    if !branch_ok {
        return Err(invalid("branch_id", "is not a branch of this company"));
    }
    if !dept_ok {
        return Err(invalid("department_id", "is not a department of this company"));
    }
    if !role_ok {
        return Err(invalid("role_id", "is not a role of this company"));
    }
    if let Some(role) = req.role_id {
        ctx.principal.require(&COMPANY_MEMBERS_ASSIGN)?;
        if !roles::assignable(&mut ctx).await?.contains(&role) {
            return Err(AppError::Forbidden("you can only assign roles whose permissions you hold".into()));
        }
    }
    let already: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM company_memberships m JOIN users u ON u.id = m.user_id
                         WHERE u.email = $1 AND m.status IN ('active', 'suspended'))",
    )
    .bind(&email)
    .fetch_one(ctx.tx.conn())
    .await?;
    if already {
        return Err(invalid("email", "already belongs to a member of this company"));
    }

    sqlx::query(
        "UPDATE company_invitations SET status = 'revoked', revoked_at = now() WHERE email = $1 AND status = 'pending'",
    )
    .bind(&email)
    .execute(ctx.tx.conn())
    .await?;
    let id = Uuid::now_v7();
    let token = crypto::random_token(32);
    let company_id = ctx.company_id();
    let inviter = ctx.user.user_id;
    sqlx::query(
        "INSERT INTO company_invitations (id, company_id, email, role_id, branch_id, department_id, job_title,
                                          token_hash, invited_by, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, now() + make_interval(days => $10))",
    )
    .bind(id)
    .bind(company_id)
    .bind(&email)
    .bind(req.role_id)
    .bind(req.branch_id)
    .bind(req.department_id)
    .bind(&job_title)
    .bind(crypto::sha256(token.as_bytes()))
    .bind(inviter)
    .bind(INVITATION_TTL_DAYS)
    .execute(ctx.tx.conn())
    .await?;
    ctx.audit(&meta, "company.invitation.created", "invitation", id, json!({ "email": email, "role_id": req.role_id }))
        .await?;
    let inv: Invitation =
        sqlx::query_as(&format!("{SELECT} WHERE i.id = $1")).bind(id).fetch_one(ctx.tx.conn()).await?;
    let (company_name, inviter_name): (String, String) =
        sqlx::query_as("SELECT c.name, u.full_name FROM companies c, users u WHERE c.id = $1 AND u.id = $2")
            .bind(company_id)
            .bind(inviter)
            .fetch_one(ctx.tx.conn())
            .await?;
    ctx.commit().await?;

    let link = format!("{}/invite?token={token}", state.config.public_web_url.trim_end_matches('/'));
    let mail = OutgoingMail {
        to: email,
        subject: format!("{inviter_name} invited you to {company_name} on Ledger"),
        body: format!(
            "{inviter_name} invited you to join {company_name} on Ledger.\n\n\
             Accept the invitation within {INVITATION_TTL_DAYS} days:\n{link}\n\n\
             If you weren't expecting this, you can ignore this email."
        ),
    };
    if let Err(e) = state.mailer.send(mail).await {
        tracing::error!(error = %e, "failed to send invitation email");
    }
    Ok((StatusCode::CREATED, Json(inv)))
}

/// Withdraw a pending invitation.
#[utoipa::path(delete, path = "/api/v1/invitations/{id}", tag = "organisation", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    responses((status = 204), (status = 403), (status = 404)))]
pub async fn revoke(mut ctx: CompanyCtx, meta: ClientMeta, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    ctx.principal.require(&COMPANY_MEMBERS_CREATE)?;
    let row: Option<(String, Option<Uuid>, Option<Uuid>)> = sqlx::query_as(
        "SELECT email, branch_id, department_id FROM company_invitations WHERE id = $1 AND status = 'pending'",
    )
    .bind(id)
    .fetch_optional(ctx.tx.conn())
    .await?;
    let (email, branch_id, department_id) = row.ok_or(AppError::NotFound)?;
    ctx.principal
        .require_for(&COMPANY_MEMBERS_CREATE, &RecordAttrs { owner_user_id: None, branch_id, department_id })?;
    sqlx::query("UPDATE company_invitations SET status = 'revoked', revoked_at = now() WHERE id = $1")
        .bind(id)
        .execute(ctx.tx.conn())
        .await?;
    ctx.audit(&meta, "company.invitation.revoked", "invitation", id, json!({ "email": email })).await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct TokenQuery {
    pub token: String,
}

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct InvitationPreview {
    pub company_name: String,
    pub company_logo_url: Option<String>,
    pub email: String,
    pub inviter_name: Option<String>,
    /// `pending`, `accepted`, `revoked` or `expired`.
    pub status: String,
    pub expires_at: DateTime<Utc>,
}

/// What an invitation link is for (no sign-in needed; the token is the key).
#[utoipa::path(get, path = "/api/v1/invitations/preview", tag = "organisation", params(TokenQuery),
    responses((status = 200, body = InvitationPreview), (status = 404), (status = 429)))]
pub async fn preview(
    State(state): State<AppState>,
    meta: ClientMeta,
    Query(q): Query<TokenQuery>,
) -> AppResult<Json<InvitationPreview>> {
    state.limiter.hit(&format!("invite:preview:{}", meta.ip_key()), 60, std::time::Duration::from_secs(3600)).await?;
    let mut tx = TenantTx::begin(&state.pool, TenantContext::default()).await?;
    let row: Option<InvitationPreview> = sqlx::query_as("SELECT * FROM invitation_preview($1)")
        .bind(crypto::sha256(q.token.trim().as_bytes()))
        .fetch_optional(tx.conn())
        .await?;
    tx.commit().await?;
    let mut p = row.ok_or(AppError::NotFound)?;
    if p.status == "pending" && p.expires_at <= Utc::now() {
        p.status = "expired".into();
    }
    Ok(Json(p))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct AcceptInvitation {
    pub token: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Accepted {
    pub company_id: Uuid,
}

/// Join the company. You must be signed in with the invited email address.
#[utoipa::path(post, path = "/api/v1/invitations/accept", tag = "organisation", security(("bearer" = [])),
    request_body = AcceptInvitation,
    responses((status = 200, body = Accepted), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn accept(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(req): Json<AcceptInvitation>,
) -> AppResult<Json<Accepted>> {
    state.limiter.hit(&format!("invite:accept:{}", auth.user_id), 30, std::time::Duration::from_secs(3600)).await?;
    let mut tx = TenantTx::begin(&state.pool, TenantContext::user_only(auth.user_id)).await?;
    let result: Result<Uuid, sqlx::Error> = sqlx::query_scalar("SELECT accept_invitation($1)")
        .bind(crypto::sha256(req.token.trim().as_bytes()))
        .fetch_one(tx.conn())
        .await;
    match result {
        Ok(company_id) => {
            tx.commit().await?;
            Ok(Json(Accepted { company_id }))
        }
        Err(e) => {
            let msg = e.as_database_error().map(|d| d.message().to_owned()).unwrap_or_default();
            Err(match msg.as_str() {
                "invitation_invalid" => AppError::NotFound,
                "invitation_expired" => invalid("token", "this invitation has expired; ask for a new one"),
                "invitation_email_mismatch" => {
                    AppError::Forbidden("this invitation was sent to a different email address".into())
                }
                "already_member" => AppError::Conflict("you are already a member of this company".into()),
                _ => e.into(),
            })
        }
    }
}
