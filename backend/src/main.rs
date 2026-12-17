use std::sync::Arc;

use anyhow::Context;
use crm_api::{AppState, config::Config, db, router, telemetry};
use tokio::net::TcpListener;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let config = Config::from_env()?;
    telemetry::init(config.log_format);

    match std::env::args().nth(1).as_deref() {
        Some("migrate") => {
            let url = config
                .migration_database_url
                .as_deref()
                .context("MIGRATION_DATABASE_URL (owner role) is required for `migrate`")?;
            db::migrate(url).await?;
            tracing::info!("migrations applied");
            return Ok(());
        }
        Some("serve") | None => {}
        Some(other) => anyhow::bail!("unknown command `{other}` (expected `serve` or `migrate`)"),
    }

    let pool =
        db::connect(&config.database_url, config.database_max_connections).await.context("connecting to database")?;
    let addr = config.bind_addr;
    tracing::info!(?config, "starting crm-api");

    let app = router(AppState { pool: pool.clone(), config: Arc::new(config) });
    let listener = TcpListener::bind(addr).await.with_context(|| format!("binding {addr}"))?;
    tracing::info!(%addr, "listening");
    axum::serve(listener, app.into_make_service_with_connect_info::<std::net::SocketAddr>())
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    pool.close().await;
    tracing::info!("shut down cleanly");
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            s.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! { _ = ctrl_c => {}, _ = terminate => {} }
}
