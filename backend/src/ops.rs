//! Operator commands that run against the database as the owner role:
//! re-encrypting sensitive columns after a key change, and checking a
//! restored database.

use std::collections::BTreeMap;

use anyhow::Context;
use serde_json::{Value, json};
use sqlx::{PgPool, Row, postgres::PgPoolOptions};
use uuid::Uuid;

use crate::config::{AuthConfig, Config};

/// Every encrypted column: (table, key column, ciphertext column).
pub const ENCRYPTED: [(&str, &str, &str); 5] = [
    ("mfa_totp", "user_id", "secret_ciphertext"),
    ("employee_compensation", "id", "ciphertext"),
    ("webhooks", "id", "secret_enc"),
    ("messaging_providers", "id", "secret_enc"),
    ("server_settings", "id", "value_enc"),
];

pub async fn owner_pool(config: &Config) -> anyhow::Result<PgPool> {
    let url = config
        .migration_database_url
        .as_deref()
        .context("MIGRATION_DATABASE_URL (owner role) is required for this command")?;
    PgPoolOptions::new().max_connections(2).connect(url).await.context("connecting as the owner role")
}

/// Rows per key id in each encrypted table (`null` = written before key ids).
pub async fn key_usage(pool: &PgPool) -> anyhow::Result<Value> {
    let mut out = serde_json::Map::new();
    for (table, _, _) in ENCRYPTED {
        let rows = sqlx::query(&format!("SELECT key_id, count(*) AS n FROM {table} GROUP BY key_id ORDER BY key_id"))
            .fetch_all(pool)
            .await?;
        let mut m = BTreeMap::new();
        for r in rows {
            let id: Option<String> = r.get("key_id");
            m.insert(id.unwrap_or_else(|| "null".into()), r.get::<i64, _>("n"));
        }
        out.insert(table.into(), json!(m));
    }
    Ok(Value::Object(out))
}

/// Re-encrypt every value that is not under the current key, in small
/// committed batches (safe to stop and run again). Returns per-table counts;
/// values no configured key can open are reported and left alone.
pub async fn rotate_keys(pool: &PgPool, auth: &AuthConfig) -> anyhow::Result<Value> {
    let mut report = serde_json::Map::new();
    for (table, pk, col) in ENCRYPTED {
        let (mut rotated, mut failed): (u64, Vec<Uuid>) = (0, Vec::new());
        loop {
            let mut tx = pool.begin().await?;
            let rows = sqlx::query(&format!(
                "SELECT {pk} AS pk, {col} AS blob, key_id FROM {table}
                  WHERE key_id IS DISTINCT FROM $1 AND NOT ({pk} = ANY($2))
                  ORDER BY {pk} LIMIT 200 FOR UPDATE SKIP LOCKED"
            ))
            .bind(&auth.data_key_id)
            .bind(&failed)
            .fetch_all(&mut *tx)
            .await?;
            if rows.is_empty() {
                tx.commit().await?;
                break;
            }
            for r in rows {
                let id: Uuid = r.get("pk");
                let blob: Vec<u8> = r.get("blob");
                let key_id: Option<String> = r.get("key_id");
                match auth.open(key_id.as_deref(), &blob) {
                    Ok(plain) => {
                        sqlx::query(&format!("UPDATE {table} SET {col} = $2, key_id = $3 WHERE {pk} = $1"))
                            .bind(id)
                            .bind(auth.seal(&plain))
                            .bind(&auth.data_key_id)
                            .execute(&mut *tx)
                            .await?;
                        rotated += 1;
                    }
                    Err(_) => failed.push(id),
                }
            }
            tx.commit().await?;
        }
        report.insert(table.into(), json!({ "rotated": rotated, "unreadable": failed }));
    }
    Ok(Value::Object(report))
}

/// Checks a (restored) database is complete and usable: migrations match
/// this build, row-level security is on for every tenant table, the runtime
/// role exists, and encrypted values open with the configured keys.
pub async fn verify(pool: &PgPool, auth: &AuthConfig) -> anyhow::Result<(bool, Value)> {
    let mut ok = true;
    let mut problems: Vec<String> = Vec::new();

    let applied: Vec<i64> = sqlx::query_scalar("SELECT version FROM _sqlx_migrations WHERE success ORDER BY version")
        .fetch_all(pool)
        .await?;
    let expected: Vec<i64> = crate::db::MIGRATOR.iter().map(|m| m.version).collect();
    if applied != expected {
        ok = false;
        problems.push(format!("migrations differ: database has {} of {} expected", applied.len(), expected.len()));
    }

    let unprotected: Vec<String> = sqlx::query_scalar(
        "SELECT c.relname FROM pg_class c JOIN pg_attribute a ON a.attrelid = c.oid
          WHERE c.relnamespace = 'public'::regnamespace AND c.relkind IN ('r', 'p') AND a.attname = 'company_id'
            AND NOT a.attisdropped AND NOT c.relrowsecurity AND NOT c.relispartition
            AND c.relname NOT IN ('storage_trash')
          ORDER BY 1",
    )
    .fetch_all(pool)
    .await?;
    if !unprotected.is_empty() {
        ok = false;
        problems.push(format!("row-level security is off on: {}", unprotected.join(", ")));
    }

    let role: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'crm_app')").fetch_one(pool).await?;
    if !role {
        ok = false;
        problems.push("the runtime role crm_app does not exist; create it before starting the API".into());
    }

    let mut counts = serde_json::Map::new();
    for t in ["companies", "users", "company_memberships", "leads", "customers", "opportunities", "tasks", "documents"]
    {
        let n: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM {t}")).fetch_one(pool).await?;
        counts.insert(t.into(), json!(n));
    }
    let audit: Option<chrono::DateTime<chrono::Utc>> =
        sqlx::query_scalar("SELECT max(occurred_at) FROM audit_logs").fetch_one(pool).await?;

    // Every encrypted value must open, or the backup is useless for it.
    let mut unreadable = 0u64;
    let mut checked = 0u64;
    for (table, _, col) in ENCRYPTED {
        let rows = sqlx::query(&format!("SELECT {col} AS blob, key_id FROM {table}")).fetch_all(pool).await?;
        for r in rows {
            checked += 1;
            let blob: Vec<u8> = r.get("blob");
            let key_id: Option<String> = r.get("key_id");
            if auth.open(key_id.as_deref(), &blob).is_err() {
                unreadable += 1;
            }
        }
    }
    if unreadable > 0 {
        ok = false;
        problems.push(format!("{unreadable} of {checked} encrypted values do not open with the configured keys"));
    }

    Ok((
        ok,
        json!({
            "ok": ok,
            "problems": problems,
            "migrations": applied.len(),
            "rows": counts,
            "latest_audit_entry": audit,
            "encrypted_values_checked": checked,
        }),
    ))
}
