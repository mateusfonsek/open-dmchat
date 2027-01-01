use std::sync::Arc;

use anyhow::{Context, Result};
use dmchat_api::{ApiConfig, AppState};
use dmchat_jobs::SystemClock;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<()> {
    // A local `.env` file is optional; real environment variables win.
    let _ = dotenvy::dotenv();
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let config = ApiConfig::from_env()?;
    if config.access_key.is_none() {
        tracing::warn!("ACCESS_KEY_REQUIRED=false: anyone with the address can use this DMChat");
    }
    let pool = dmchat_db::connect(config.database_url.expose())
        .await
        .context("connecting to the database")?;
    dmchat_api::seed_templates(&pool)
        .await
        .context("seeding templates")?;

    let app = dmchat_api::router(AppState {
        pool,
        clock: Arc::new(SystemClock),
        login: Arc::new(config.login),
        graph: Arc::new(dmchat_channel_instagram::graph::HttpGraphApi::default()),
        webhook: Arc::new(config.webhook),
        access_key: config.access_key,
    });
    let listener = tokio::net::TcpListener::bind(config.bind_addr)
        .await
        .with_context(|| format!("binding {}", config.bind_addr))?;
    tracing::info!(addr = %config.bind_addr, "api listening");
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

/// Resolves on Ctrl-C or SIGTERM (sent by container runtimes on stop).
async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {}
        _ = terminate => {}
    }
}
