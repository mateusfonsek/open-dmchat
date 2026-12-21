//! Postgres access for DMChat.
//!
//! Repositories are plain async functions taking any sqlx executor, so callers
//! choose between a pool and an open transaction (`&mut *tx`). Functions in
//! this crate that are not scoped to an Account are system code and say so.

pub mod account;
pub mod activity;
pub mod automation;
pub mod contact;
pub mod inbound;
pub mod raw_event;
pub mod run;
pub mod sent_message;
pub mod template;

use sqlx::postgres::{PgPool, PgPoolOptions};

/// All migrations of the database, applied in timestamp order.
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

/// Opens a connection pool.
pub async fn connect(database_url: &str) -> sqlx::Result<PgPool> {
    let pool = PgPoolOptions::new()
        .max_connections(10)
        .connect(database_url)
        .await?;
    let bypass: bool = sqlx::query_scalar(
        "SELECT rolsuper OR rolbypassrls FROM pg_roles WHERE rolname=current_user",
    )
    .fetch_one(&pool)
    .await?;
    if bypass {
        return Err(sqlx::Error::Protocol(
            "DATABASE_URL must use a role without SUPERUSER or BYPASSRLS".into(),
        ));
    }
    Ok(pool)
}

/// Applies pending migrations.
pub async fn migrate(pool: &PgPool) -> Result<(), sqlx::migrate::MigrateError> {
    MIGRATOR.run(pool).await
}

pub mod session;
pub mod token;
