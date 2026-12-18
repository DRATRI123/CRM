//! Documents: files with versions, in the company library or attached to a
//! record (lead, customer, opportunity, project, employee).
//!
//! Access:
//! * attached documents are visible to whoever may see the record (and holds
//!   `documents.files.view` at all); uploading also needs
//!   `documents.files.create`, and for employee files the employee themself
//!   or `hr.employees.edit` over them;
//! * library documents follow the `documents.files.*` scopes, measured
//!   against the uploader and their branch and department;
//! * changing or deleting needs `documents.files.edit` / `.delete` over the
//!   document (uploaders may always add versions to their own files).
//!
//! Uploads are the raw request body. The type is decided from the file's
//! first bytes, never from what the client claims, and only common office,
//! PDF, image and plain-text formats are accepted.

use axum::{
    Json,
    body::Bytes,
    extract::{Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::{
    AppState,
    auth::invalid,
    authz::{
        RecordAttrs,
        catalog::{
            CRM_CUSTOMERS_VIEW, CRM_LEADS_VIEW, DOCUMENTS_FILES_CREATE, DOCUMENTS_FILES_DELETE, DOCUMENTS_FILES_EDIT,
            DOCUMENTS_FILES_VIEW, HR_EMPLOYEES_EDIT, HR_EMPLOYEES_VIEW, SALES_OPPORTUNITIES_VIEW,
        },
    },
    company::{CompanyCtx, clean_optional, clean_required, nullable},
    error::{AppError, AppResult},
    http::client::ClientMeta,
};

pub const RECORD_TYPES: [&str; 5] = ["lead", "customer", "opportunity", "project", "employee"];

// ---------------------------------------------------------------------------
// File types
// ---------------------------------------------------------------------------

/// Decide what a file is from its bytes (and, for container formats, its
/// extension). `None`: not accepted.
pub fn sniff(bytes: &[u8], file_name: &str) -> Option<&'static str> {
    let ext = file_name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    let starts = |sig: &[u8]| bytes.starts_with(sig);
    if starts(b"%PDF-") {
        return Some("application/pdf");
    }
    if starts(b"\x89PNG\r\n\x1a\n") {
        return Some("image/png");
    }
    if starts(b"\xFF\xD8\xFF") {
        return Some("image/jpeg");
    }
    if starts(b"GIF87a") || starts(b"GIF89a") {
        return Some("image/gif");
    }
    if bytes.len() >= 12 && starts(b"RIFF") && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    if starts(b"PK\x03\x04") {
        return match ext.as_str() {
            "docx" => Some("application/vnd.openxmlformats-officedocument.wordprocessingml.document"),
            "xlsx" => Some("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"),
            "pptx" => Some("application/vnd.openxmlformats-officedocument.presentationml.presentation"),
            "odt" => Some("application/vnd.oasis.opendocument.text"),
            "ods" => Some("application/vnd.oasis.opendocument.spreadsheet"),
            "odp" => Some("application/vnd.oasis.opendocument.presentation"),
            _ => None,
        };
    }
    if starts(b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1") {
        return match ext.as_str() {
            "doc" => Some("application/msword"),
            "xls" => Some("application/vnd.ms-excel"),
            "ppt" => Some("application/vnd.ms-powerpoint"),
            _ => None,
        };
    }
    // Plain text: valid UTF-8 without NUL bytes, and a text extension (so an
    // HTML or SVG file renamed to .exe is still refused).
    let text = std::str::from_utf8(bytes).is_ok() && !bytes.contains(&0);
    match (text, ext.as_str()) {
        (true, "csv") => Some("text/csv"),
        (true, "txt" | "md" | "log") => Some("text/plain"),
        _ => None,
    }
}

/// Types the browser may show inline (others always download).
pub fn previewable(content_type: &str) -> bool {
    matches!(
        content_type,
        "application/pdf" | "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "text/plain" | "text/csv"
    )
}

/// The name a file was uploaded with (percent-encoded `x-file-name`), without
/// any path and control characters.
pub fn clean_file_name(headers: &HeaderMap) -> AppResult<String> {
    let raw = headers
        .get("x-file-name")
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| invalid("file", "the x-file-name header is required"))?;
    let decoded = percent_decode(raw).ok_or_else(|| invalid("file", "the file name is not valid UTF-8"))?;
    let base = decoded.rsplit(['/', '\\']).next().unwrap_or_default();
    let name: String = base.chars().filter(|c| !c.is_control()).collect::<String>().trim().chars().take(200).collect();
    if name.is_empty() || name == "." || name == ".." {
        return Err(invalid("file", "the file needs a name"));
    }
    Ok(name)
}

fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hex = std::str::from_utf8(&b[i + 1..i + 3]).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

// ---------------------------------------------------------------------------
// Access
// ---------------------------------------------------------------------------

/// A record a document can be attached to, after checking the caller sees it.
struct Linked {
    attrs: RecordAttrs,
    label: String,
    /// Employee files: the employee's user id.
    employee_user: Option<Uuid>,
}

async fn linked(ctx: &mut CompanyCtx, record_type: &str, id: Uuid) -> AppResult<Linked> {
    let hidden = |ok: bool| if ok { Ok(()) } else { Err(AppError::NotFound) };
    match record_type {
        "lead" => {
            let attrs = crate::crm::lead_attrs(ctx, id).await?;
            hidden(ctx.principal.decide(&CRM_LEADS_VIEW).permits(&ctx.principal, &attrs))?;
            let label = sqlx::query_scalar("SELECT full_name FROM leads WHERE id = $1")
                .bind(id)
                .fetch_one(ctx.tx.conn())
                .await?;
            Ok(Linked { attrs, label, employee_user: None })
        }
        "customer" => {
            let attrs = crate::crm::customer_attrs(ctx, id).await?;
            hidden(ctx.principal.decide(&CRM_CUSTOMERS_VIEW).permits(&ctx.principal, &attrs))?;
            let label = sqlx::query_scalar("SELECT display_name FROM customers WHERE id = $1")
                .bind(id)
                .fetch_one(ctx.tx.conn())
                .await?;
            Ok(Linked { attrs, label, employee_user: None })
        }
        "opportunity" => {
            let attrs = crate::sales::opportunity_attrs(ctx, id).await?;
            hidden(ctx.principal.decide(&SALES_OPPORTUNITIES_VIEW).permits(&ctx.principal, &attrs))?;
            let label = sqlx::query_scalar("SELECT title FROM opportunities WHERE id = $1")
                .bind(id)
                .fetch_one(ctx.tx.conn())
                .await?;
            Ok(Linked { attrs, label, employee_user: None })
        }
        "project" => {
            let (attrs, _) = crate::work::require_project_visible(ctx, id).await?;
            let label =
                sqlx::query_scalar("SELECT name FROM projects WHERE id = $1").bind(id).fetch_one(ctx.tx.conn()).await?;
            Ok(Linked { attrs, label, employee_user: None })
        }
        "employee" => {
            let s = crate::hr::subject(ctx, id).await?;
            hidden(s.self_or(ctx, &HR_EMPLOYEES_VIEW))?;
            Ok(Linked { attrs: s.attrs(), label: s.full_name.clone(), employee_user: Some(s.user_id) })
        }
        _ => Err(invalid("record_type", "must be lead, customer, opportunity, project or employee")),
    }
}

/// May the caller add files to this record?
async fn may_attach(ctx: &mut CompanyCtx, record_type: &str, id: Uuid, l: &Linked) -> AppResult<()> {
    if !ctx.principal.decide(&DOCUMENTS_FILES_CREATE).is_allowed() {
        return Err(AppError::Forbidden("you cannot upload documents".into()));
    }
    if record_type == "employee" {
        let s = crate::hr::subject(ctx, id).await?;
        if !(l.employee_user == Some(ctx.user.user_id) || s.permits(ctx, &HR_EMPLOYEES_EDIT)) {
            return Err(AppError::Forbidden("only the employee or HR can add their documents".into()));
        }
    }
    Ok(())
}

#[derive(Debug, sqlx::FromRow)]
struct Row {
    id: Uuid,
    title: String,
    description: Option<String>,
    category: Option<String>,
    record_type: Option<String>,
    record_id: Option<Uuid>,
    owner_user_id: Uuid,
    owner_name: String,
    branch_id: Option<Uuid>,
    department_id: Option<Uuid>,
    expires_on: Option<NaiveDate>,
    current_version: i32,
    file_name: Option<String>,
    content_type: Option<String>,
    size_bytes: Option<i64>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl Row {
    fn attrs(&self) -> RecordAttrs {
        RecordAttrs {
            owner_user_id: Some(self.owner_user_id),
            branch_id: self.branch_id,
            department_id: self.department_id,
        }
    }
}

const SELECT: &str = "SELECT d.id, d.title, d.description, d.category, d.record_type, d.record_id, d.owner_user_id,
        u.full_name AS owner_name, d.branch_id, d.department_id, d.expires_on, d.current_version,
        v.file_name, v.content_type, v.size_bytes, d.created_at, d.updated_at
   FROM documents d
   JOIN users u ON u.id = d.owner_user_id
   LEFT JOIN document_versions v ON v.document_id = d.id AND v.version = d.current_version";

/// What the caller may do with a document (404 when they may not see it).
struct Rights {
    edit: bool,
    delete: bool,
    label: Option<String>,
}

async fn rights(ctx: &mut CompanyCtx, row: &Row) -> AppResult<Rights> {
    let attrs = row.attrs();
    let view = ctx.principal.decide(&DOCUMENTS_FILES_VIEW);
    let mine = row.owner_user_id == ctx.user.user_id;
    let label = match (&row.record_type, row.record_id) {
        (Some(t), Some(id)) => {
            let l = linked(ctx, t, id).await?;
            if !(view.is_allowed() || mine) {
                return Err(AppError::NotFound);
            }
            Some(l.label)
        }
        _ => {
            if !(mine || view.permits(&ctx.principal, &attrs)) {
                return Err(AppError::NotFound);
            }
            None
        }
    };
    let edit = (mine && ctx.principal.decide(&DOCUMENTS_FILES_CREATE).is_allowed())
        || ctx.principal.decide(&DOCUMENTS_FILES_EDIT).permits(&ctx.principal, &attrs);
    let delete = ctx.principal.decide(&DOCUMENTS_FILES_DELETE).permits(&ctx.principal, &attrs);
    Ok(Rights { edit, delete, label })
}

async fn load(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<Row> {
    sqlx::query_as(&format!("{SELECT} WHERE d.id = $1 AND d.deleted_at IS NULL"))
        .bind(id)
        .fetch_optional(ctx.tx.conn())
        .await?
        .ok_or(AppError::NotFound)
}

// ---------------------------------------------------------------------------
// Responses
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize, ToSchema)]
pub struct Document {
    pub id: Uuid,
    pub title: String,
    pub description: Option<String>,
    pub category: Option<String>,
    pub record_type: Option<String>,
    pub record_id: Option<Uuid>,
    pub owner_user_id: Uuid,
    pub owner_name: String,
    pub expires_on: Option<NaiveDate>,
    pub version: i32,
    pub file_name: Option<String>,
    pub content_type: Option<String>,
    pub size_bytes: Option<i64>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl From<Row> for Document {
    fn from(r: Row) -> Self {
        Document {
            id: r.id,
            title: r.title,
            description: r.description,
            category: r.category,
            record_type: r.record_type,
            record_id: r.record_id,
            owner_user_id: r.owner_user_id,
            owner_name: r.owner_name,
            expires_on: r.expires_on,
            version: r.current_version,
            file_name: r.file_name,
            content_type: r.content_type,
            size_bytes: r.size_bytes,
            created_at: r.created_at,
            updated_at: r.updated_at,
        }
    }
}

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct Version {
    pub version: i32,
    pub file_name: String,
    pub content_type: String,
    pub size_bytes: i64,
    pub sha256: String,
    pub note: Option<String>,
    pub uploaded_by_name: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DocumentDetail {
    #[serde(flatten)]
    pub document: Document,
    /// Name of the record it is attached to.
    pub record_label: Option<String>,
    pub versions: Vec<Version>,
    pub can_edit: bool,
    pub can_delete: bool,
    pub previewable: bool,
}

async fn detail(ctx: &mut CompanyCtx, id: Uuid) -> AppResult<DocumentDetail> {
    let row = load(ctx, id).await?;
    let r = rights(ctx, &row).await?;
    let versions: Vec<Version> = sqlx::query_as(
        "SELECT v.version, v.file_name, v.content_type, v.size_bytes, v.sha256, v.note, u.full_name AS uploaded_by_name, v.created_at
           FROM document_versions v JOIN users u ON u.id = v.uploaded_by
          WHERE v.document_id = $1 ORDER BY v.version DESC",
    )
    .bind(id)
    .fetch_all(ctx.tx.conn())
    .await?;
    let previewable = row.content_type.as_deref().is_some_and(previewable);
    Ok(DocumentDetail {
        document: row.into(),
        record_label: r.label,
        versions,
        can_edit: r.edit,
        can_delete: r.delete,
        previewable,
    })
}

// ---------------------------------------------------------------------------
// Handlers
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize, IntoParams)]
pub struct ListQuery {
    /// With `record_id`: the documents attached to that record. Without: the library.
    pub record_type: Option<String>,
    pub record_id: Option<Uuid>,
    /// Search in titles and file names.
    pub q: Option<String>,
    pub category: Option<String>,
    /// Only documents expiring within 30 days (or already expired).
    pub expiring: Option<bool>,
    pub page: Option<i64>,
    pub per_page: Option<i64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DocumentPage {
    pub items: Vec<Document>,
    pub total: i64,
    /// The caller may upload here.
    pub can_upload: bool,
}

/// Documents in the library, or attached to one record.
#[utoipa::path(get, path = "/api/v1/documents", tag = "documents", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ListQuery),
    responses((status = 200, body = DocumentPage), (status = 404)))]
pub async fn list(mut ctx: CompanyCtx, Query(q): Query<ListQuery>) -> AppResult<Json<DocumentPage>> {
    let (page, per_page, offset) = crate::crm::paging(q.page, q.per_page);
    let _ = page;
    let pattern = crate::crm::like_pattern(q.q.as_deref());
    let view = ctx.principal.decide(&DOCUMENTS_FILES_VIEW);
    let me = ctx.user.user_id;
    let (where_record, scope, can_upload) = match (q.record_type.as_deref(), q.record_id) {
        (Some(t), Some(id)) => {
            let l = linked(&mut ctx, t, id).await?;
            let can = may_attach(&mut ctx, t, id, &l).await.is_ok();
            if !view.is_allowed() {
                // Only their own uploads for someone without document access.
                (Some((t.to_owned(), id)), Some(json!([])), can)
            } else {
                (Some((t.to_owned(), id)), None, can)
            }
        }
        (None, None) => {
            let attrs = RecordAttrs {
                owner_user_id: Some(me),
                branch_id: ctx.principal.branch_id,
                department_id: ctx.principal.department_id,
            };
            let can = ctx.principal.decide(&DOCUMENTS_FILES_CREATE).permits(&ctx.principal, &attrs);
            (None, Some(view.scope_filter(&ctx.principal)), can)
        }
        _ => return Err(invalid("record_id", "record_type and record_id go together")),
    };
    let wh = "d.deleted_at IS NULL
          AND (($1::text IS NULL AND d.record_type IS NULL) OR (d.record_type = $1 AND d.record_id = $2))
          AND ($3::jsonb IS NULL OR d.owner_user_id = $4 OR app_scope_permits($3, d.owner_user_id, d.branch_id, d.department_id))
          AND ($5::text IS NULL OR d.title ILIKE $5 OR v.file_name ILIKE $5)
          AND ($6::text IS NULL OR d.category = $6)
          AND ($7::boolean IS NOT TRUE OR (d.expires_on IS NOT NULL AND d.expires_on <= current_date + 30))";
    let (rt, rid) = where_record.map(|(t, id)| (Some(t), Some(id))).unwrap_or((None, None));
    // An empty filter matches nothing, so only `owner_user_id = me` passes.
    let total: i64 = sqlx::query_scalar(&format!(
        "SELECT count(*) FROM documents d LEFT JOIN document_versions v ON v.document_id = d.id AND v.version = d.current_version WHERE {wh}"
    ))
    .bind(&rt)
    .bind(rid)
    .bind(&scope)
    .bind(me)
    .bind(&pattern)
    .bind(&q.category)
    .bind(q.expiring)
    .fetch_one(ctx.tx.conn())
    .await?;
    let rows: Vec<Row> = sqlx::query_as(&format!(
        "{SELECT} WHERE {wh} ORDER BY (d.expires_on IS NULL), CASE WHEN $7 THEN d.expires_on END, d.updated_at DESC LIMIT $8 OFFSET $9"
    ))
    .bind(&rt)
    .bind(rid)
    .bind(&scope)
    .bind(me)
    .bind(&pattern)
    .bind(&q.category)
    .bind(q.expiring)
    .bind(per_page)
    .bind(offset)
    .fetch_all(ctx.tx.conn())
    .await?;
    ctx.commit().await?;
    Ok(Json(DocumentPage { items: rows.into_iter().map(Into::into).collect(), total, can_upload }))
}

/// Categories in use in the library, for filters and suggestions.
#[utoipa::path(get, path = "/api/v1/documents/categories", tag = "documents", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 200, body = Vec<String>)))]
pub async fn categories(mut ctx: CompanyCtx) -> AppResult<Json<Vec<String>>> {
    let rows: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT category FROM documents
          WHERE deleted_at IS NULL AND record_type IS NULL AND category IS NOT NULL ORDER BY 1 LIMIT 200",
    )
    .fetch_all(ctx.tx.conn())
    .await?;
    ctx.commit().await?;
    Ok(Json(rows))
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct UploadQuery {
    /// Defaults to the file name without its extension.
    pub title: Option<String>,
    pub description: Option<String>,
    pub category: Option<String>,
    pub record_type: Option<String>,
    pub record_id: Option<Uuid>,
    pub expires_on: Option<NaiveDate>,
}

struct Stored {
    key: String,
    file_name: String,
    content_type: &'static str,
    size: i64,
    sha256: String,
}

/// Check and store an upload; the object exists once this returns.
async fn store(
    state: &AppState,
    company: Uuid,
    document: Uuid,
    version_id: Uuid,
    headers: &HeaderMap,
    body: &Bytes,
) -> AppResult<Stored> {
    if body.is_empty() {
        return Err(invalid("file", "the file is empty"));
    }
    if body.len() > state.config.max_upload_bytes {
        return Err(invalid("file", "the file is too large"));
    }
    let file_name = clean_file_name(headers)?;
    let content_type = sniff(body, &file_name).ok_or_else(|| {
        invalid("file", "this file type is not accepted (PDF, images, office documents, CSV or text)")
    })?;
    let key = format!("{company}/{document}/{version_id}");
    state
        .storage
        .put(&key, body.clone(), content_type)
        .await
        .map_err(|e| AppError::Unavailable(format!("file storage is not available: {e}")))?;
    Ok(Stored { key, file_name, content_type, size: body.len() as i64, sha256: hex::encode(Sha256::digest(body)) })
}

async fn insert_version(
    ctx: &mut CompanyCtx,
    document: Uuid,
    version_id: Uuid,
    version: i32,
    s: &Stored,
    note: Option<String>,
) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO document_versions (company_id, id, document_id, version, file_name, content_type, size_bytes, sha256, storage_key, note, uploaded_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
    )
    .bind(ctx.company_id())
    .bind(version_id)
    .bind(document)
    .bind(version)
    .bind(&s.file_name)
    .bind(s.content_type)
    .bind(s.size)
    .bind(&s.sha256)
    .bind(&s.key)
    .bind(note)
    .bind(ctx.user.user_id)
    .execute(ctx.tx.conn())
    .await?;
    Ok(())
}

/// Upload a document. The body is the file; `x-file-name` carries its
/// (percent-encoded) name.
#[utoipa::path(post, path = "/api/v1/documents", tag = "documents", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"),
        ("x-file-name" = String, Header, description = "Percent-encoded file name"), UploadQuery),
    request_body(content = Vec<u8>, content_type = "application/octet-stream"),
    responses((status = 201, body = DocumentDetail), (status = 403), (status = 404), (status = 422)))]
pub async fn upload(
    State(state): State<AppState>,
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Query(q): Query<UploadQuery>,
    headers: HeaderMap,
    body: Bytes,
) -> AppResult<(StatusCode, Json<DocumentDetail>)> {
    let me = ctx.user.user_id;
    let (record, attrs) = match (q.record_type.as_deref(), q.record_id) {
        (Some(t), Some(id)) => {
            let l = linked(&mut ctx, t, id).await?;
            may_attach(&mut ctx, t, id, &l).await?;
            (Some((t.to_owned(), id)), l.attrs)
        }
        (None, None) => {
            let attrs = RecordAttrs {
                owner_user_id: Some(me),
                branch_id: ctx.principal.branch_id,
                department_id: ctx.principal.department_id,
            };
            ctx.principal.require_for(&DOCUMENTS_FILES_CREATE, &attrs)?;
            (None, attrs)
        }
        _ => return Err(invalid("record_id", "record_type and record_id go together")),
    };
    let description = q.description.as_deref().map(|d| clean_optional("description", d, 2000)).transpose()?.flatten();
    let category = q.category.as_deref().map(|c| clean_optional("category", c, 60)).transpose()?.flatten();
    let file_name = clean_file_name(&headers)?;
    let default_title =
        file_name.rsplit_once('.').map(|(s, _)| s).filter(|s| !s.trim().is_empty()).unwrap_or(&file_name);
    let title = clean_required("title", q.title.as_deref().unwrap_or(default_title), 200)?;

    let id = Uuid::now_v7();
    let version_id = Uuid::now_v7();
    let stored = store(&state, ctx.company_id(), id, version_id, &headers, &body).await?;
    let result: AppResult<()> = async {
        sqlx::query(
            "INSERT INTO documents (company_id, id, title, description, category, record_type, record_id, owner_user_id,
                                    branch_id, department_id, expires_on, current_version)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, 1)",
        )
        .bind(ctx.company_id())
        .bind(id)
        .bind(&title)
        .bind(&description)
        .bind(&category)
        .bind(record.as_ref().map(|r| r.0.as_str()))
        .bind(record.as_ref().map(|r| r.1))
        .bind(me)
        .bind(attrs.branch_id)
        .bind(attrs.department_id)
        .bind(q.expires_on)
        .execute(ctx.tx.conn())
        .await?;
        insert_version(&mut ctx, id, version_id, 1, &stored, None).await?;
        ctx.audit(
            &meta,
            "document.uploaded",
            "document",
            id,
            json!({ "title": title, "file_name": stored.file_name, "size": stored.size, "record_type": record.as_ref().map(|r| &r.0), "record_id": record.as_ref().map(|r| r.1) }),
        )
        .await?;
        Ok(())
    }
    .await;
    if let Err(e) = result {
        let _ = state.storage.delete(&stored.key).await;
        return Err(e);
    }
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(d)))
}

#[utoipa::path(get, path = "/api/v1/documents/{id}", tag = "documents", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    responses((status = 200, body = DocumentDetail), (status = 404)))]
pub async fn get(mut ctx: CompanyCtx, Path(id): Path<Uuid>) -> AppResult<Json<DocumentDetail>> {
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct DocumentPatch {
    pub title: Option<String>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<String>)]
    pub description: Option<Option<String>>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<String>)]
    pub category: Option<Option<String>>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(value_type = Option<NaiveDate>)]
    pub expires_on: Option<Option<NaiveDate>>,
}

#[utoipa::path(patch, path = "/api/v1/documents/{id}", tag = "documents", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)), request_body = DocumentPatch,
    responses((status = 200, body = DocumentDetail), (status = 403), (status = 404), (status = 422)))]
pub async fn update(
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Json(req): Json<DocumentPatch>,
) -> AppResult<Json<DocumentDetail>> {
    let row = load(&mut ctx, id).await?;
    if !rights(&mut ctx, &row).await?.edit {
        return Err(AppError::Forbidden("you cannot change this document".into()));
    }
    let title = req.title.as_deref().map(|t| clean_required("title", t, 200)).transpose()?;
    let description = match &req.description {
        Some(Some(d)) => Some(clean_optional("description", d, 2000)?),
        Some(None) => Some(None),
        None => None,
    };
    let category = match &req.category {
        Some(Some(c)) => Some(clean_optional("category", c, 60)?),
        Some(None) => Some(None),
        None => None,
    };
    sqlx::query(
        "UPDATE documents SET
            title = coalesce($2, title),
            description = CASE WHEN $3 THEN $4 ELSE description END,
            category = CASE WHEN $5 THEN $6 ELSE category END,
            expires_on = CASE WHEN $7 THEN $8 ELSE expires_on END,
            -- A new expiry date starts the reminders again.
            reminded_stage = CASE WHEN $7 AND $8 IS DISTINCT FROM expires_on THEN NULL ELSE reminded_stage END,
            updated_at = now()
          WHERE id = $1",
    )
    .bind(id)
    .bind(&title)
    .bind(description.is_some())
    .bind(description.clone().flatten())
    .bind(category.is_some())
    .bind(category.clone().flatten())
    .bind(req.expires_on.is_some())
    .bind(req.expires_on.flatten())
    .execute(ctx.tx.conn())
    .await?;
    ctx.audit(
        &meta,
        "document.updated",
        "document",
        id,
        json!({ "title": title, "category": category, "expires_on": req.expires_on }),
    )
    .await?;
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok(Json(d))
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct VersionQuery {
    /// What changed in this version.
    pub note: Option<String>,
}

/// Upload a new version of a document.
#[utoipa::path(post, path = "/api/v1/documents/{id}/versions", tag = "documents", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path),
        ("x-file-name" = String, Header, description = "Percent-encoded file name"), VersionQuery),
    request_body(content = Vec<u8>, content_type = "application/octet-stream"),
    responses((status = 201, body = DocumentDetail), (status = 403), (status = 404), (status = 422)))]
pub async fn add_version(
    State(state): State<AppState>,
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path(id): Path<Uuid>,
    Query(q): Query<VersionQuery>,
    headers: HeaderMap,
    body: Bytes,
) -> AppResult<(StatusCode, Json<DocumentDetail>)> {
    let row = load(&mut ctx, id).await?;
    if !rights(&mut ctx, &row).await?.edit {
        return Err(AppError::Forbidden("you cannot change this document".into()));
    }
    let note = q.note.as_deref().map(|n| clean_optional("note", n, 500)).transpose()?.flatten();
    let next: i32 = sqlx::query_scalar("UPDATE documents SET current_version = current_version + 1, updated_at = now() WHERE id = $1 RETURNING current_version")
        .bind(id)
        .fetch_one(ctx.tx.conn())
        .await?;
    let version_id = Uuid::now_v7();
    let stored = store(&state, ctx.company_id(), id, version_id, &headers, &body).await?;
    let result: AppResult<()> = async {
        insert_version(&mut ctx, id, version_id, next, &stored, note).await?;
        ctx.audit(
            &meta,
            "document.version_added",
            "document",
            id,
            json!({ "version": next, "file_name": stored.file_name, "size": stored.size }),
        )
        .await?;
        Ok(())
    }
    .await;
    if let Err(e) = result {
        let _ = state.storage.delete(&stored.key).await;
        return Err(e);
    }
    let d = detail(&mut ctx, id).await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(d)))
}

/// Delete a document and every version (files are removed from storage by the worker).
#[utoipa::path(delete, path = "/api/v1/documents/{id}", tag = "documents", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path)),
    responses((status = 204), (status = 403), (status = 404)))]
pub async fn delete(mut ctx: CompanyCtx, meta: ClientMeta, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    let row = load(&mut ctx, id).await?;
    if !rights(&mut ctx, &row).await?.delete {
        return Err(AppError::Forbidden("you cannot delete this document".into()));
    }
    sqlx::query(
        "INSERT INTO storage_trash (storage_key, company_id)
         SELECT storage_key, company_id FROM document_versions WHERE document_id = $1 ON CONFLICT DO NOTHING",
    )
    .bind(id)
    .execute(ctx.tx.conn())
    .await?;
    sqlx::query("DELETE FROM document_versions WHERE document_id = $1").bind(id).execute(ctx.tx.conn()).await?;
    sqlx::query("UPDATE documents SET deleted_at = now(), current_version = 0 WHERE id = $1")
        .bind(id)
        .execute(ctx.tx.conn())
        .await?;
    ctx.audit(
        &meta,
        "document.deleted",
        "document",
        id,
        json!({ "title": row.title, "versions": row.current_version }),
    )
    .await?;
    ctx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct ContentQuery {
    /// Show in the browser (PDF, images and text only) instead of downloading.
    pub inline: Option<bool>,
}

/// The file of one version.
#[utoipa::path(get, path = "/api/v1/documents/{id}/versions/{version}/content", tag = "documents", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"), ("id" = Uuid, Path), ("version" = i32, Path), ContentQuery),
    responses((status = 200, content_type = "application/octet-stream"), (status = 404)))]
pub async fn content(
    State(state): State<AppState>,
    mut ctx: CompanyCtx,
    meta: ClientMeta,
    Path((id, version)): Path<(Uuid, i32)>,
    Query(q): Query<ContentQuery>,
) -> AppResult<Response> {
    let row = load(&mut ctx, id).await?;
    rights(&mut ctx, &row).await?;
    let v: (String, String, String) = sqlx::query_as(
        "SELECT storage_key, file_name, content_type FROM document_versions WHERE document_id = $1 AND version = $2",
    )
    .bind(id)
    .bind(version)
    .fetch_optional(ctx.tx.conn())
    .await?
    .ok_or(AppError::NotFound)?;
    if row.record_type.as_deref() == Some("employee") {
        // Employee files are personal: every read is on the audit trail.
        ctx.audit(&meta, "document.downloaded", "document", id, json!({ "version": version })).await?;
    }
    ctx.commit().await?;
    let bytes = state
        .storage
        .get(&v.0)
        .await
        .map_err(|e| AppError::Unavailable(format!("file storage is not available: {e}")))?;
    let inline = q.inline == Some(true) && previewable(&v.2);
    let encoded: String = v
        .1
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }
        })
        .collect();
    let ascii: String =
        v.1.chars().map(|c| if c.is_ascii_alphanumeric() || "-._ ".contains(c) { c } else { '_' }).collect();
    let disposition =
        format!("{}; filename=\"{ascii}\"; filename*=UTF-8''{encoded}", if inline { "inline" } else { "attachment" });
    let mut res = bytes.into_response();
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_str(&v.2).map_err(|e| AppError::Internal(e.into()))?);
    h.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&disposition).map_err(|e| AppError::Internal(e.into()))?,
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-store"));
    h.insert(
        "content-security-policy",
        HeaderValue::from_static(
            "default-src 'none'; img-src 'self'; style-src 'unsafe-inline'; frame-ancestors 'none'; sandbox",
        ),
    );
    Ok(res)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_judged_by_their_bytes() {
        assert_eq!(sniff(b"%PDF-1.7 ...", "x.exe"), Some("application/pdf"));
        assert_eq!(sniff(b"\x89PNG\r\n\x1a\n....", "a.png"), Some("image/png"));
        assert_eq!(
            sniff(b"PK\x03\x04....", "report.XLSX"),
            Some("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet")
        );
        assert_eq!(sniff(b"PK\x03\x04....", "app.jar"), None);
        assert_eq!(sniff("name,amount\nआयुर्वेद,10\n".as_bytes(), "list.csv"), Some("text/csv"));
        assert_eq!(sniff(b"<svg onload=alert(1)>", "x.svg"), None);
        assert_eq!(sniff(b"<html><script>", "page.txt.html"), None);
        assert_eq!(sniff(b"MZ\x90\x00", "setup.txt"), None);
        assert_eq!(sniff(b"\x00\x01binary", "data.txt"), None);
    }

    #[test]
    fn file_names_lose_paths_and_control_characters() {
        let mut h = HeaderMap::new();
        h.insert("x-file-name", HeaderValue::from_static("..%2F..%2Fetc%2Fpasswd"));
        assert_eq!(clean_file_name(&h).unwrap(), "passwd");
        h.insert("x-file-name", HeaderValue::from_static("C:%5Cdocs%5CGST%20certificate%0A.pdf"));
        assert_eq!(clean_file_name(&h).unwrap(), "GST certificate.pdf");
        h.insert("x-file-name", HeaderValue::from_static("%E0%AA%86%E0%AA%AF.pdf"));
        assert_eq!(clean_file_name(&h).unwrap(), "આય.pdf");
        h.insert("x-file-name", HeaderValue::from_static("..%2F"));
        assert!(clean_file_name(&h).is_err());
        h.insert("x-file-name", HeaderValue::from_static("%FF%FE"));
        assert!(clean_file_name(&h).is_err());
    }
}
