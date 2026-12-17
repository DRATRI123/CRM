//! Database access: connection pools and tenant-scoped transactions.
//!
//! **Rule:** handlers never run queries on the bare pool for tenant data.
//! They open a [`TenantTx`], which sets the transaction-local settings
//! `app.company_id` / `app.user_id` that every Row-Level Security policy
//! reads. Because the settings are `LOCAL`, they disappear at commit or
//! rollback and can never leak to the next request using the same pooled
//! connection.

use std::time::Duration;

use sqlx::{
    PgConnection, PgPool, Postgres, Transaction,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use uuid::Uuid;

pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

pub async fn connect(url: &str, max_connections: u32) -> Result<PgPool, sqlx::Error> {
    let opts: PgConnectOptions = url.parse()?;
    let opts = opts.application_name("crm-api");
    PgPoolOptions::new()
        .max_connections(max_connections)
        .acquire_timeout(Duration::from_secs(5))
        .idle_timeout(Duration::from_secs(600))
        .connect_with(opts)
        .await
}

/// Apply pending migrations using an owner connection.
pub async fn migrate(owner_url: &str) -> anyhow::Result<()> {
    let pool = connect(owner_url, 2).await?;
    MIGRATOR.run(&pool).await?;
    pool.close().await;
    Ok(())
}

/// Who is acting and in which company. Either may be absent: no company
/// means only platform-level rows the user personally owns are visible.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TenantContext {
    pub user_id: Option<Uuid>,
    pub company_id: Option<Uuid>,
}

impl TenantContext {
    pub fn new(user_id: Uuid, company_id: Uuid) -> Self {
        Self { user_id: Some(user_id), company_id: Some(company_id) }
    }

    pub fn user_only(user_id: Uuid) -> Self {
        Self { user_id: Some(user_id), company_id: None }
    }
}

/// A transaction with RLS context applied.
pub struct TenantTx {
    tx: Transaction<'static, Postgres>,
    ctx: TenantContext,
}

impl TenantTx {
    pub async fn begin(pool: &PgPool, ctx: TenantContext) -> Result<Self, sqlx::Error> {
        let mut tx = pool.begin().await?;
        let fmt = |v: Option<Uuid>| v.map(|u| u.to_string()).unwrap_or_default();
        sqlx::query("SELECT set_config('app.company_id', $1, true), set_config('app.user_id', $2, true)")
            .bind(fmt(ctx.company_id))
            .bind(fmt(ctx.user_id))
            .execute(&mut *tx)
            .await?;
        Ok(Self { tx, ctx })
    }

    pub fn context(&self) -> TenantContext {
        self.ctx
    }

    /// The connection to run queries on.
    pub fn conn(&mut self) -> &mut PgConnection {
        &mut self.tx
    }

    pub async fn commit(self) -> Result<(), sqlx::Error> {
        self.tx.commit().await
    }

    pub async fn rollback(self) -> Result<(), sqlx::Error> {
        self.tx.rollback().await
    }
}
