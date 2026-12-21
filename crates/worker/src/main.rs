use std::sync::Arc;

use anyhow::{Context, Result};
use dmchat_channel_instagram::graph::HttpGraphApi;
use dmchat_jobs::SystemClock;
use dmchat_worker::{WorkerConfig, WorkerContext};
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

    let config = WorkerConfig::from_env()?;
    let pool = dmchat_db::connect(&config.database_url)
        .await
        .context("connecting to the database")?;
    dmchat_db::migrate(&pool)
        .await
        .context("running migrations")?;

    let ctx = WorkerContext {
        choose_reply: |variants| {
            use rand::seq::IndexedRandom;
            variants.choose(&mut rand::rng())
        },
        pool,
        clock: Arc::new(SystemClock),
        graph: Arc::new(HttpGraphApi::default()),
        send_interval: config.send_interval,
        throttle_budget: config.throttle_budget,
        token_key: config.token_key.clone(),
    };
    tracing::info!("worker started");
    dmchat_worker::run(ctx, config.poll_interval, shutdown_signal()).await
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
