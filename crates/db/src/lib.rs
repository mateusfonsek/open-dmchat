//! Postgres access for DMChat.
//!
//! Repositories are plain async functions taking any sqlx executor, so callers
//! choose between a pool and an open transaction (`&mut *tx`). Functions in
//! this crate that are not scoped to an Account are system code and say so.

pub mod account;
pub mod raw_event;

use sqlx::postgres::{PgPool, PgPoolOptions};

/// All migrations of the database, applied in timestamp order.
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

/// Opens a connection pool.
pub async fn connect(database_url: &str) -> sqlx::Result<PgPool> {
    PgPoolOptions::new()
        .max_connections(10)
        .connect(database_url)
        .await
}

/// Applies pending migrations.
pub async fn migrate(pool: &PgPool) -> Result<(), sqlx::migrate::MigrateError> {
    MIGRATOR.run(pool).await
}

pub mod session;
pub mod token;
