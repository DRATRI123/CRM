//! Importing leads and customers from CSV or Excel files.
//!
//! Two steps, both stateless: `POST /imports/parse` reads the file (CSV with
//! `,` `;` or tab, or .xlsx / .xls / .ods) and returns its columns and rows;
//! the person maps columns to fields; `POST /imports` sends the mapped rows.
//! Every row goes through the same rules as creating the record by hand
//! (required fields, formats, custom fields, owner placement, permissions,
//! duplicates, workflows and webhooks), each in its own savepoint, so a bad
//! row is reported and skipped without losing the others. A dry run does
//! all of that and rolls back.

use std::io::Cursor;

use axum::{
    Json,
    body::Bytes,
    extract::Query,
    http::{HeaderMap, StatusCode},
};
use calamine::{Data, Reader, open_workbook_auto_from_rs};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::{
    auth::invalid,
    authz::{
        AccessDecision, Scope,
        catalog::{CRM_CUSTOMERS_CREATE, CRM_IMPORTS_CREATE, CRM_LEADS_CREATE},
    },
    company::CompanyCtx,
    crm::{customers, leads},
    custom::entity::fields_of,
    documents::clean_file_name,
    error::{AppError, AppResult},
    http::client::ClientMeta,
};

pub const MAX_ROWS: usize = 5000;
pub const MAX_COLUMNS: usize = 100;
const MAX_PROBLEMS: usize = 500;

// ---------------------------------------------------------------------------
// Reading files
// ---------------------------------------------------------------------------

/// Split delimited text into rows (RFC 4180 quoting; the delimiter is the
/// most frequent of `,` `;` and tab in the first line).
pub fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let first = text.lines().next().unwrap_or("");
    let delim = [',', ';', '\t']
        .into_iter()
        .max_by_key(|d| {
            let mut quoted = false;
            first
                .chars()
                .filter(|c| {
                    if *c == '"' {
                        quoted = !quoted;
                    }
                    !quoted && c == d
                })
                .count()
        })
        .unwrap_or(',');
    let mut rows = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    cell.push('"');
                    chars.next();
                } else {
                    quoted = false;
                }
            } else {
                cell.push(c);
            }
        } else if c == '"' && cell.is_empty() {
            quoted = true;
        } else if c == delim {
            row.push(std::mem::take(&mut cell));
        } else if c == '\n' || c == '\r' {
            if c == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            row.push(std::mem::take(&mut cell));
            rows.push(std::mem::take(&mut row));
        } else {
            cell.push(c);
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows
}

fn cell_text(d: &Data) -> String {
    match d {
        Data::Empty | Data::Error(_) => String::new(),
        Data::String(s) => s.clone(),
        Data::Int(i) => i.to_string(),
        Data::Float(f) if f.fract() == 0.0 && f.abs() < 1e15 => format!("{}", *f as i64),
        Data::Float(f) => f.to_string(),
        Data::Bool(b) => b.to_string(),
        Data::DateTime(dt) => match dt.as_datetime() {
            Some(t) if t.time() == chrono::NaiveTime::MIN => t.date().format("%Y-%m-%d").to_string(),
            Some(t) => t.format("%Y-%m-%dT%H:%M:%S").to_string(),
            None => String::new(),
        },
        Data::DateTimeIso(s) | Data::DurationIso(s) => s.clone(),
    }
}

/// Rows of the first sheet of a workbook.
pub fn parse_workbook(bytes: &[u8]) -> Result<Vec<Vec<String>>, String> {
    let mut wb = open_workbook_auto_from_rs(Cursor::new(bytes.to_vec()))
        .map_err(|_| "this spreadsheet could not be read; save it as .xlsx or CSV and try again".to_owned())?;
    let range = wb
        .worksheet_range_at(0)
        .ok_or("the spreadsheet has no sheets")?
        .map_err(|_| "the first sheet could not be read".to_owned())?;
    Ok(range.rows().take(MAX_ROWS + 2).map(|r| r.iter().map(cell_text).collect()).collect())
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ParsedFile {
    pub file_name: String,
    /// Column titles from the first non-empty row.
    pub headers: Vec<String>,
    /// Data rows, as text, padded to the number of columns.
    pub rows: Vec<Vec<String>>,
}

fn tidy(mut rows: Vec<Vec<String>>, file_name: String) -> Result<ParsedFile, String> {
    for r in rows.iter_mut() {
        for c in r.iter_mut() {
            *c = c.trim().to_owned();
        }
    }
    rows.retain(|r| r.iter().any(|c| !c.is_empty()));
    if rows.is_empty() {
        return Err("the file is empty".into());
    }
    let mut headers = rows.remove(0);
    let width = rows.iter().map(Vec::len).chain([headers.len()]).max().unwrap_or(0);
    // Drop trailing columns that are empty everywhere.
    let used = (0..width)
        .rev()
        .find(|i| {
            headers.get(*i).is_some_and(|h| !h.is_empty())
                || rows.iter().any(|r| r.get(*i).is_some_and(|c| !c.is_empty()))
        })
        .map_or(0, |i| i + 1);
    if used > MAX_COLUMNS {
        return Err(format!("the file has more than {MAX_COLUMNS} columns"));
    }
    if rows.len() > MAX_ROWS {
        return Err(format!("the file has more than {MAX_ROWS} rows; split it into smaller files"));
    }
    headers.resize(used, String::new());
    for (i, h) in headers.iter_mut().enumerate() {
        if h.is_empty() {
            *h = format!("Column {}", i + 1);
        }
        *h = h.chars().take(120).collect();
    }
    for r in rows.iter_mut() {
        r.resize(used, String::new());
        for c in r.iter_mut() {
            if c.chars().count() > 10_000 {
                *c = c.chars().take(10_000).collect();
            }
        }
    }
    Ok(ParsedFile { file_name, headers, rows })
}

/// Read a CSV or spreadsheet (raw body; name in `X-File-Name`).
#[utoipa::path(post, path = "/api/v1/imports/parse", tag = "integrations", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company"),
           ("X-File-Name" = String, Header, description = "Percent-encoded file name")),
    request_body(content = Vec<u8>, content_type = "application/octet-stream"),
    responses((status = 200, body = ParsedFile), (status = 403), (status = 422)))]
pub async fn parse(ctx: CompanyCtx, headers: HeaderMap, body: Bytes) -> AppResult<Json<ParsedFile>> {
    ctx.principal.require(&CRM_IMPORTS_CREATE)?;
    let file_name = clean_file_name(&headers).unwrap_or_else(|_| "import.csv".into());
    if body.is_empty() {
        return Err(invalid("file", "the file is empty"));
    }
    let spreadsheet = body.starts_with(b"PK\x03\x04") || body.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]);
    let rows = if spreadsheet {
        parse_workbook(&body).map_err(|m| invalid("file", &m))?
    } else {
        if body.iter().take(8192).any(|b| *b == 0) {
            return Err(invalid("file", "use a CSV file or an Excel workbook (.xlsx, .xls, .ods)"));
        }
        parse_csv(&String::from_utf8_lossy(&body))
    };
    let parsed = tidy(rows, file_name).map_err(|m| invalid("file", &m))?;
    ctx.commit().await?;
    Ok(Json(parsed))
}

// ---------------------------------------------------------------------------
// Fields
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize, ToSchema, Clone)]
pub struct ImportField {
    /// `full_name`, `email`, `address.city`, `custom.region`, …
    pub key: String,
    pub label: String,
    pub required: bool,
    /// Header names that map here automatically (lower case).
    pub aliases: Vec<String>,
    /// For custom fields: their type.
    pub field_type: Option<String>,
}

fn builtin(key: &str, label: &str, required: bool, aliases: &[&str]) -> ImportField {
    ImportField {
        key: key.into(),
        label: label.into(),
        required,
        aliases: aliases.iter().map(|a| (*a).to_owned()).collect(),
        field_type: None,
    }
}

fn builtin_fields(entity: &str) -> Vec<ImportField> {
    let mut f = match entity {
        "lead" => vec![
            builtin(
                "full_name",
                "Full name",
                true,
                &["name", "full name", "contact", "contact name", "lead name", "person"],
            ),
            builtin("company_name", "Company", false, &["company", "organisation", "organization", "business", "firm"]),
            builtin("title", "Job title", false, &["title", "job title", "designation", "position"]),
            builtin(
                "estimated_value",
                "Estimated value",
                false,
                &["value", "estimated value", "amount", "budget", "deal value"],
            ),
            builtin("currency", "Currency", false, &["currency"]),
        ],
        _ => vec![
            builtin(
                "display_name",
                "Name",
                true,
                &["name", "customer", "customer name", "display name", "client", "company"],
            ),
            builtin("kind", "Type (individual / business)", false, &["type", "kind", "customer type"]),
            builtin("legal_name", "Legal name", false, &["legal name", "registered name"]),
            builtin("website", "Website", false, &["website", "web", "url", "site"]),
            builtin("tax_id", "Tax ID / GSTIN", false, &["gst", "gstin", "gst number", "tax id", "vat", "pan"]),
            builtin("industry", "Industry", false, &["industry", "sector", "segment"]),
        ],
    };
    f.extend([
        builtin("email", "Email", false, &["email", "e-mail", "email address", "mail"]),
        builtin(
            "phone",
            "Phone",
            false,
            &["phone", "mobile", "phone number", "mobile number", "contact number", "whatsapp", "tel"],
        ),
        builtin("source", "Source", false, &["source", "lead source", "channel"]),
        builtin("tags", "Tags (comma separated)", false, &["tags", "labels"]),
        builtin(
            "owner_email",
            "Owner (email of a colleague)",
            false,
            &["owner", "owner email", "assigned to", "sales rep"],
        ),
        builtin("address.line1", "Address line 1", false, &["address", "address line 1", "street"]),
        builtin("address.line2", "Address line 2", false, &["address line 2"]),
        builtin("address.city", "City", false, &["city", "town"]),
        builtin("address.state", "State", false, &["state", "province", "region"]),
        builtin(
            "address.postal_code",
            "Postal code",
            false,
            &["pin", "pincode", "pin code", "zip", "postal code", "postcode"],
        ),
        builtin("address.country", "Country", false, &["country"]),
    ]);
    if entity == "lead" {
        f.push(builtin("description", "Notes", false, &["notes", "description", "remarks", "comments"]));
    }
    f
}

const IMPORTABLE_CUSTOM: [&str; 13] = [
    "text",
    "textarea",
    "number",
    "currency",
    "percent",
    "date",
    "datetime",
    "boolean",
    "select",
    "multi_select",
    "email",
    "phone",
    "url",
];

async fn fields_for(ctx: &mut CompanyCtx, entity: &str) -> AppResult<(Vec<ImportField>, Vec<crate::custom::Field>)> {
    let mut out = builtin_fields(entity);
    let custom: Vec<crate::custom::Field> = fields_of(ctx, entity)
        .await?
        .into_iter()
        .filter(|f| f.archived_at.is_none() && IMPORTABLE_CUSTOM.contains(&f.field_type.as_str()))
        .collect();
    for c in &custom {
        out.push(ImportField {
            key: format!("custom.{}", c.key),
            label: c.label.clone(),
            required: c.required,
            aliases: vec![c.label.to_lowercase(), c.key.to_lowercase()],
            field_type: Some(c.field_type.clone()),
        });
    }
    Ok((out, custom))
}

fn check_entity(entity: &str) -> AppResult<()> {
    if entity == "lead" || entity == "customer" { Ok(()) } else { Err(invalid("entity", "must be lead or customer")) }
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct FieldsQuery {
    /// `lead` or `customer`.
    pub entity: String,
}

#[utoipa::path(get, path = "/api/v1/imports/fields", tag = "integrations", security(("bearer" = [])),
    params(FieldsQuery, ("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 200, body = [ImportField]), (status = 403)))]
pub async fn fields(mut ctx: CompanyCtx, Query(q): Query<FieldsQuery>) -> AppResult<Json<Vec<ImportField>>> {
    ctx.principal.require(&CRM_IMPORTS_CREATE)?;
    check_entity(&q.entity)?;
    let (f, _) = fields_for(&mut ctx, &q.entity).await?;
    ctx.commit().await?;
    Ok(Json(f))
}

// ---------------------------------------------------------------------------
// Running an import
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize, ToSchema)]
pub struct RunImport {
    /// `lead` or `customer`.
    pub entity: String,
    #[serde(default)]
    pub file_name: Option<String>,
    /// Column index → field key (see `/imports/fields`); unmapped columns are ignored.
    pub mapping: std::collections::BTreeMap<usize, String>,
    pub rows: Vec<Vec<String>>,
    /// Check every row and roll back.
    #[serde(default)]
    pub dry_run: bool,
    /// `skip` (default) leaves rows matching an existing lead or customer by
    /// email or phone; `create` imports them anyway.
    #[serde(default)]
    pub duplicates: Option<String>,
    /// Customers: type for rows without one (`individual` or `business`).
    #[serde(default)]
    pub default_kind: Option<String>,
}

#[derive(Debug, Serialize, ToSchema, Clone)]
pub struct Problem {
    /// Data row, counted from 1 (the header is not counted).
    pub row: usize,
    pub field: Option<String>,
    pub message: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ImportResult {
    /// Set when the import was saved (not for dry runs).
    pub id: Option<Uuid>,
    pub dry_run: bool,
    pub total: usize,
    pub created: usize,
    pub skipped: usize,
    pub rejected: usize,
    pub problems: Vec<Problem>,
}

fn truthy(s: &str) -> Option<bool> {
    match s.trim().to_lowercase().as_str() {
        "yes" | "y" | "true" | "1" | "x" | "✓" | "हाँ" | "હા" => Some(true),
        "no" | "n" | "false" | "0" | "" | "नहीं" | "ના" => Some(false),
        _ => None,
    }
}

/// Text from a cell → the JSON a custom field expects.
fn custom_value(f: &crate::custom::Field, raw: &str) -> Result<Value, String> {
    let choices: Vec<(String, String)> = f
        .options
        .get("choices")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|c| Some((c.get("value")?.as_str()?.to_owned(), c.get("label")?.as_str()?.to_owned())))
                .collect()
        })
        .unwrap_or_default();
    let choice = |s: &str| -> Result<String, String> {
        let s = s.trim();
        choices
            .iter()
            .find(|(v, l)| v.eq_ignore_ascii_case(s) || l.eq_ignore_ascii_case(s))
            .map(|(v, _)| v.clone())
            .ok_or_else(|| format!("“{s}” is not one of the choices"))
    };
    Ok(match f.field_type.as_str() {
        "boolean" => json!(truthy(raw).ok_or("must be yes or no")?),
        "select" => json!(choice(raw)?),
        "multi_select" => json!(
            raw.split([',', ';'])
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(choice)
                .collect::<Result<Vec<_>, _>>()?
        ),
        "date" => {
            let s = raw.trim();
            let d = chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d")
                .or_else(|_| chrono::NaiveDate::parse_from_str(s, "%d/%m/%Y"))
                .or_else(|_| chrono::NaiveDate::parse_from_str(s, "%d-%m-%Y"))
                .map_err(|_| "must be a date like 2026-12-31 or 31/12/2026".to_owned())?;
            json!(d.format("%Y-%m-%d").to_string())
        }
        "datetime" => {
            let s = raw.trim();
            let t = DateTime::parse_from_rfc3339(s)
                .map(|d| d.with_timezone(&Utc))
                .or_else(|_| chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S").map(|n| n.and_utc()))
                .or_else(|_| chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").map(|n| n.and_utc()))
                .map_err(|_| "must be a date and time like 2026-12-31 14:30".to_owned())?;
            json!(t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
        }
        _ => json!(raw.trim()),
    })
}

fn tags(raw: &str) -> Vec<String> {
    raw.split([',', ';']).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect()
}

/// Problems from an error, keyed by the field names the create rules use.
fn problems_of(row: usize, e: &AppError, out: &mut Vec<Problem>) {
    match e {
        AppError::Validation(Value::Object(m)) => {
            for (k, v) in m {
                out.push(Problem {
                    row,
                    field: Some(k.clone()),
                    message: v.as_str().unwrap_or("is not valid").to_owned(),
                });
            }
        }
        AppError::Forbidden(m) | AppError::BadRequest(m) | AppError::Conflict(m) => {
            out.push(Problem { row, field: None, message: m.clone() });
        }
        AppError::NotFound => {
            out.push(Problem { row, field: None, message: "refers to something that does not exist".into() })
        }
        _ => out.push(Problem { row, field: None, message: "could not be saved".into() }),
    }
}

struct Lookups {
    sources: Vec<(Uuid, String)>,
    members: Vec<(Uuid, String)>,
}

#[utoipa::path(post, path = "/api/v1/imports", tag = "integrations", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")), request_body = RunImport,
    responses((status = 200, body = ImportResult), (status = 403), (status = 422)))]
pub async fn run(mut ctx: CompanyCtx, meta: ClientMeta, Json(req): Json<RunImport>) -> AppResult<Json<ImportResult>> {
    ctx.principal.require(&CRM_IMPORTS_CREATE)?;
    check_entity(&req.entity)?;
    ctx.principal.require(if req.entity == "lead" { &CRM_LEADS_CREATE } else { &CRM_CUSTOMERS_CREATE })?;
    if req.rows.is_empty() {
        return Err(invalid("rows", "there is nothing to import"));
    }
    if req.rows.len() > MAX_ROWS {
        return Err(invalid("rows", &format!("import at most {MAX_ROWS} rows at a time")));
    }
    let allow_duplicate = match req.duplicates.as_deref() {
        None | Some("skip") => false,
        Some("create") => true,
        Some(_) => return Err(invalid("duplicates", "must be skip or create")),
    };
    let default_kind = req.default_kind.clone().unwrap_or_else(|| "business".into());
    if default_kind != "individual" && default_kind != "business" {
        return Err(invalid("default_kind", "must be individual or business"));
    }
    let (fields, custom) = fields_for(&mut ctx, &req.entity).await?;
    let mut mapped: Vec<(usize, String)> = Vec::new();
    for (col, key) in &req.mapping {
        if key.is_empty() {
            continue;
        }
        if !fields.iter().any(|f| &f.key == key) {
            return Err(invalid("mapping", &format!("unknown field {key}")));
        }
        if mapped.iter().any(|(_, k)| k == key) {
            return Err(invalid("mapping", &format!("{key} is mapped to more than one column")));
        }
        mapped.push((*col, key.clone()));
    }
    for f in fields.iter().filter(|f| f.required) {
        if !mapped.iter().any(|(_, k)| k == &f.key) {
            return Err(invalid("mapping", &format!("map a column to {}", f.label)));
        }
    }
    let lookups = Lookups {
        sources: sqlx::query_as("SELECT id, lower(name) FROM lead_sources").fetch_all(ctx.tx.conn()).await?,
        members: sqlx::query_as(
            "SELECT u.id, lower(u.email) FROM company_memberships m JOIN users u ON u.id = m.user_id
              WHERE m.company_id = $1 AND m.status = 'active'",
        )
        .bind(ctx.company_id())
        .fetch_all(ctx.tx.conn())
        .await?,
    };

    let mut result = ImportResult {
        id: None,
        dry_run: req.dry_run,
        total: req.rows.len(),
        created: 0,
        skipped: 0,
        rejected: 0,
        problems: Vec::new(),
    };
    for (i, cells) in req.rows.iter().enumerate() {
        let n = i + 1;
        let get = |key: &str| -> String {
            mapped
                .iter()
                .find(|(_, k)| k == key)
                .and_then(|(c, _)| cells.get(*c))
                .map(|s| s.trim().to_owned())
                .unwrap_or_default()
        };
        let mut row_problems: Vec<Problem> = Vec::new();
        // Values every record type shares.
        let mut address = Map::new();
        for part in ["line1", "line2", "city", "state", "postal_code", "country"] {
            let v = get(&format!("address.{part}"));
            if !v.is_empty() {
                address.insert(part.into(), json!(v));
            }
        }
        let source = get("source");
        let source_id = if source.is_empty() {
            None
        } else {
            match lookups.sources.iter().find(|(_, s)| *s == source.to_lowercase()) {
                Some((id, _)) => Some(*id),
                None => {
                    row_problems.push(Problem {
                        row: n,
                        field: Some("source".into()),
                        message: format!("“{source}” is not a lead source; add it in CRM settings first"),
                    });
                    None
                }
            }
        };
        let owner = get("owner_email");
        let owner_user_id = if owner.is_empty() {
            None
        } else {
            match lookups.members.iter().find(|(_, e)| *e == owner.to_lowercase()) {
                Some((id, _)) => Some(*id),
                None => {
                    row_problems.push(Problem {
                        row: n,
                        field: Some("owner_email".into()),
                        message: format!("{owner} is not a member of this company"),
                    });
                    None
                }
            }
        };
        let mut custom_values = Map::new();
        for f in &custom {
            let v = get(&format!("custom.{}", f.key));
            if v.is_empty() {
                continue;
            }
            match custom_value(f, &v) {
                Ok(j) => {
                    custom_values.insert(f.key.clone(), j);
                }
                Err(m) => row_problems.push(Problem { row: n, field: Some(format!("custom.{}", f.key)), message: m }),
            }
        }
        if !row_problems.is_empty() {
            result.rejected += 1;
            result.problems.extend(row_problems);
            continue;
        }
        let opt = |k: &str| Some(get(k)).filter(|s| !s.is_empty());
        let custom = (!custom_values.is_empty()).then_some(custom_values);
        sqlx::query("SAVEPOINT import_row").execute(ctx.tx.conn()).await?;
        let outcome = if req.entity == "lead" {
            let lead = leads::CreateLead {
                full_name: get("full_name"),
                company_name: opt("company_name"),
                title: opt("title"),
                email: opt("email"),
                phone: opt("phone"),
                source_id,
                estimated_value: opt("estimated_value"),
                currency: opt("currency"),
                tags: tags(&get("tags")),
                address: Some(Value::Object(address)),
                description: opt("description"),
                owner_user_id,
                allow_duplicate,
                custom,
            };
            leads::insert(&mut ctx, &meta, &lead).await
        } else {
            let kind = match get("kind").to_lowercase().as_str() {
                "" => default_kind.clone(),
                "individual" | "person" | "personal" | "b2c" => "individual".into(),
                "business" | "company" | "organisation" | "organization" | "b2b" => "business".into(),
                other => other.to_owned(),
            };
            let customer = customers::CreateCustomer {
                kind,
                display_name: get("display_name"),
                legal_name: opt("legal_name"),
                email: opt("email"),
                phone: opt("phone"),
                website: opt("website"),
                tax_id: opt("tax_id"),
                industry: opt("industry"),
                tags: tags(&get("tags")),
                source_id,
                owner_user_id,
                address: (!address.is_empty()).then_some(Value::Object(address)),
                allow_duplicate,
                custom,
            };
            customers::insert(&mut ctx, &meta, &customer).await
        };
        match outcome {
            Ok(_) => {
                sqlx::query("RELEASE SAVEPOINT import_row").execute(ctx.tx.conn()).await?;
                result.created += 1;
            }
            Err(e) => {
                sqlx::query("ROLLBACK TO SAVEPOINT import_row").execute(ctx.tx.conn()).await?;
                if matches!(e, AppError::Conflict(_)) && !allow_duplicate {
                    result.skipped += 1;
                    result.problems.push(Problem {
                        row: n,
                        field: None,
                        message: "skipped: a lead or customer with this email or phone already exists".into(),
                    });
                } else {
                    result.rejected += 1;
                    problems_of(n, &e, &mut result.problems);
                }
            }
        }
    }
    result.problems.truncate(MAX_PROBLEMS);
    if req.dry_run {
        ctx.tx.rollback().await?;
        return Ok(Json(result));
    }
    let file_name = req.file_name.as_deref().map(|n| {
        let base = n.rsplit(['/', '\\']).next().unwrap_or_default();
        base.chars().filter(|c| !c.is_control()).take(200).collect::<String>().trim().to_owned()
    });
    let file_name = file_name.filter(|n| !n.is_empty());
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO imports (company_id, entity, file_name, total, created, skipped, rejected, problems, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) RETURNING id",
    )
    .bind(ctx.company_id())
    .bind(&req.entity)
    .bind(&file_name)
    .bind(result.total as i32)
    .bind(result.created as i32)
    .bind(result.skipped as i32)
    .bind(result.rejected as i32)
    .bind(json!(result.problems))
    .bind(ctx.user.user_id)
    .fetch_one(ctx.tx.conn())
    .await?;
    ctx.audit(
        &meta,
        "crm.imported",
        "import",
        id,
        json!({ "entity": req.entity, "file_name": file_name, "created": result.created, "skipped": result.skipped,
                "rejected": result.rejected }),
    )
    .await?;
    ctx.commit().await?;
    result.id = Some(id);
    Ok(Json(result))
}

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct ImportRecord {
    pub id: Uuid,
    pub entity: String,
    pub file_name: Option<String>,
    pub total: i32,
    pub created: i32,
    pub skipped: i32,
    pub rejected: i32,
    #[schema(value_type = Vec<Object>)]
    pub problems: Value,
    pub created_by_name: String,
    pub created_at: DateTime<Utc>,
}

/// Recent imports (yours, or everyone's with company-wide import rights).
#[utoipa::path(get, path = "/api/v1/imports", tag = "integrations", security(("bearer" = [])),
    params(("X-Company-Id" = Uuid, Header, description = "Active company")),
    responses((status = 200, body = [ImportRecord]), (status = 403)))]
pub async fn history(mut ctx: CompanyCtx) -> AppResult<(StatusCode, Json<Vec<ImportRecord>>)> {
    ctx.principal.require(&CRM_IMPORTS_CREATE)?;
    let everyone = matches!(ctx.principal.decide(&CRM_IMPORTS_CREATE), AccessDecision::Allowed(c)
        if c.iter().any(|c| c.scope == Scope::Company && c.branch_id.is_none() && c.department_id.is_none()));
    let rows: Vec<ImportRecord> = sqlx::query_as(
        "SELECT i.id, i.entity, i.file_name, i.total, i.created, i.skipped, i.rejected, i.problems,
                coalesce(u.display_name, u.full_name) AS created_by_name, i.created_at
           FROM imports i JOIN users u ON u.id = i.created_by
          WHERE ($1 OR i.created_by = $2) ORDER BY i.created_at DESC LIMIT 20",
    )
    .bind(everyone)
    .bind(ctx.user.user_id)
    .fetch_all(ctx.tx.conn())
    .await?;
    ctx.commit().await?;
    Ok((StatusCode::OK, Json(rows)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_quotes_and_delimiters() {
        let rows =
            parse_csv("\u{feff}Name;Email;Notes\r\n\"Shah, Priya\";p@x.in;\"said \"\"call\"\"\nlater\"\r\nAsha;;\n");
        assert_eq!(rows[0], vec!["Name", "Email", "Notes"]);
        assert_eq!(rows[1], vec!["Shah, Priya", "p@x.in", "said \"call\"\nlater"]);
        assert_eq!(rows[2], vec!["Asha", "", ""]);
        let t = parse_csv("a\tb\n1\t2");
        assert_eq!(t[1], vec!["1", "2"]);
        let parsed = tidy(
            vec![vec!["".into(), "Email".into(), "".into()], vec!["Asha".into(), "a@x.in".into(), "".into()]],
            "f.csv".into(),
        )
        .unwrap();
        assert_eq!(parsed.headers, vec!["Column 1", "Email"]);
        assert_eq!(parsed.rows[0], vec!["Asha", "a@x.in"]);
        assert_eq!(truthy("Yes"), Some(true));
        assert_eq!(tags("vip; ayur ,"), vec!["vip", "ayur"]);
    }
}
