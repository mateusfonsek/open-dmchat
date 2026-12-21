//! Applies pending database migrations as the migrator role
//! (`MIGRATION_DATABASE_URL`). Run it before starting api and worker, which
//! connect as the runtime role and never migrate.

use anyhow::{Context, Result};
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

    let url = dmchat_api::config::migration_database_url()?;
    dmchat_db::migrate(url.expose())
        .await
        .context("running migrations")?;
    tracing::info!("migrations applied");
    Ok(())
}
