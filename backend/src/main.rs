use anyhow::Context;
use crm_api::{AppState, automation, config::Config, db, ops, router, telemetry};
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
        Some("rotate-keys") => {
            // `rotate-keys --check` only reports which key protects what.
            let pool = ops::owner_pool(&config).await?;
            let check = std::env::args().nth(2).as_deref() == Some("--check");
            let before = ops::key_usage(&pool).await?;
            let report = if check {
                serde_json::json!({ "current_key": config.auth.data_key_id, "usage": before })
            } else {
                let rotated = ops::rotate_keys(&pool, &config.auth).await?;
                serde_json::json!({
                    "current_key": config.auth.data_key_id,
                    "before": before,
                    "rotated": rotated,
                    "after": ops::key_usage(&pool).await?,
                })
            };
            println!("{}", serde_json::to_string_pretty(&report)?);
            let unreadable = report["rotated"]
                .as_object()
                .is_some_and(|t| t.values().any(|v| v["unreadable"].as_array().is_some_and(|a| !a.is_empty())));
            if unreadable {
                anyhow::bail!("some values could not be opened with any configured key; nothing was changed for them");
            }
            return Ok(());
        }
        Some("verify") => {
            let pool = ops::owner_pool(&config).await?;
            let (ok, report) = ops::verify(&pool, &config.auth).await?;
            println!("{}", serde_json::to_string_pretty(&report)?);
            if !ok {
                anyhow::bail!("verification failed");
            }
            return Ok(());
        }
        Some("serve") | Some("worker") | None => {}
        Some(other) => anyhow::bail!(
            "unknown command `{other}` (expected `serve`, `worker`, `migrate`, `rotate-keys [--check]` or `verify`)"
        ),
    }
    let worker_only = std::env::args().nth(1).as_deref() == Some("worker");

    let pool =
        db::connect(&config.database_url, config.database_max_connections).await.context("connecting to database")?;
    let addr = config.bind_addr;
    tracing::info!(?config, "starting crm-api");

    let state = AppState::from_config(pool.clone(), config).await?;
    // The workflow worker runs inside `serve` unless WORKFLOW_WORKER=off
    // (then run `crm-api worker` separately, as many as needed).
    let embedded = !matches!(std::env::var("WORKFLOW_WORKER").as_deref(), Ok("off" | "false" | "0"));
    if worker_only {
        let worker = automation::engine::spawn(state.clone());
        let notifier = crm_api::notify::spawn(state.clone());
        shutdown_signal().await;
        worker.abort();
        notifier.abort();
        pool.close().await;
        tracing::info!("worker shut down");
        return Ok(());
    }
    let worker = embedded.then(|| (automation::engine::spawn(state.clone()), crm_api::notify::spawn(state.clone())));
    let app = router(state);
    let listener = TcpListener::bind(addr).await.with_context(|| format!("binding {addr}"))?;
    tracing::info!(%addr, "listening");
    axum::serve(listener, app.into_make_service_with_connect_info::<std::net::SocketAddr>())
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    if let Some((w, n)) = worker {
        w.abort();
        n.abort();
    }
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
