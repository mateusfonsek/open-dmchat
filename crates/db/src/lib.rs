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

use std::str::FromStr;

use sqlx::postgres::{PgConnectOptions, PgPool, PgPoolOptions};

/// All migrations of the database, applied in timestamp order.
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

/// The runtime role of api and worker. Migrations grant it row access only;
/// the migrator role owns the schema (ADR-0008).
pub const RUNTIME_ROLE: &str = "dmchat_app";

/// Opens the runtime connection pool of api and worker (`DATABASE_URL`).
///
/// Refuses a role that could switch row-level security off (superuser,
/// BYPASSRLS, owner of a table or allowed to create objects) and a database
/// whose schema is behind this build.
pub async fn connect(database_url: &str) -> sqlx::Result<PgPool> {
    connect_with(PgConnectOptions::from_str(database_url)?).await
}

/// [`connect`] with parsed options.
pub async fn connect_with(options: PgConnectOptions) -> sqlx::Result<PgPool> {
    let pool = PgPoolOptions::new()
        .max_connections(10)
        .connect_with(options)
        .await?;
    let (bypass, owns, creates): (bool, bool, bool) = sqlx::query_as(
        "SELECT r.rolsuper OR r.rolbypassrls,
                EXISTS (SELECT FROM pg_class c
                        JOIN pg_namespace n ON n.oid = c.relnamespace
                        WHERE c.relowner = r.oid
                          AND n.nspname <> 'information_schema'
                          AND n.nspname !~ '^pg_'),
                has_schema_privilege('public', 'CREATE')
         FROM pg_roles r WHERE r.rolname = current_user",
    )
    .fetch_one(&pool)
    .await?;
    if bypass || owns || creates {
        return Err(sqlx::Error::Protocol(
            "DATABASE_URL must use the runtime role: no SUPERUSER or BYPASSRLS, \
             no table ownership and no CREATE on the schema (see docs/self-hosting.md)"
                .into(),
        ));
    }
    check_migrated(&pool).await?;
    Ok(pool)
}

/// Fails unless every migration of this build has been applied.
async fn check_migrated(pool: &PgPool) -> sqlx::Result<()> {
    let applied: Vec<i64> =
        sqlx::query_scalar("SELECT version FROM _sqlx_migrations WHERE success")
            .fetch_all(pool)
            .await
            .map_err(|e| {
                sqlx::Error::Protocol(format!(
                    "cannot read the migration history ({e}); run the migrate command first"
                ))
            })?;
    match MIGRATOR
        .iter()
        .find(|m| !m.migration_type.is_down_migration() && !applied.contains(&m.version))
    {
        Some(missing) => Err(sqlx::Error::Protocol(format!(
            "migration {} is not applied; run the migrate command first",
            missing.version
        ))),
        None => Ok(()),
    }
}

/// Applies pending migrations as the migrator role (`MIGRATION_DATABASE_URL`),
/// which owns the schema. api and worker never migrate.
pub async fn migrate(migration_database_url: &str) -> Result<(), sqlx::migrate::MigrateError> {
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(migration_database_url)
        .await?;
    MIGRATOR.run(&pool).await?;
    pool.close().await;
    Ok(())
}

/// Support for tests that, like production, run as the runtime role.
pub mod testing {
    use sqlx::PgPool;

    /// Password of the runtime role in `scripts/dev-role.sql` (development
    /// and CI only).
    pub const DEV_RUNTIME_PASSWORD: &str = "dmchat";

    /// Connects to the database of `migrated` (a pool of the migrator role,
    /// such as the one `#[sqlx::test]` creates) as the runtime role.
    pub async fn runtime_pool(migrated: &PgPool) -> PgPool {
        let options = migrated
            .connect_options()
            .as_ref()
            .clone()
            .username(super::RUNTIME_ROLE)
            .password(DEV_RUNTIME_PASSWORD);
        super::connect_with(options)
            .await
            .expect("connect as the runtime role (see scripts/dev-role.sql)")
    }
}

pub mod session;
pub mod token;
