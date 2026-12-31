//! Access sessions: browsers that entered the installation's access key.
//! System code, not scoped to an Account. Callers pass only digests.

use chrono::{DateTime, Utc};
use sqlx::PgPool;

/// Stores a new access session, and removes the ones that ended.
pub async fn open(
    pool: &PgPool,
    id_hash: &[u8],
    now: DateTime<Utc>,
    expires: DateTime<Utc>,
) -> sqlx::Result<()> {
    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM access_session WHERE expires_at <= $1")
        .bind(now)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO access_session (id_hash, expires_at) VALUES ($1, $2)")
        .bind(id_hash)
        .bind(expires)
        .execute(&mut *tx)
        .await?;
    tx.commit().await
}

pub async fn is_open(pool: &PgPool, id_hash: &[u8], now: DateTime<Utc>) -> sqlx::Result<bool> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT FROM access_session WHERE id_hash = $1 AND expires_at > $2)",
    )
    .bind(id_hash)
    .bind(now)
    .fetch_one(pool)
    .await
}

pub async fn close(pool: &PgPool, id_hash: &[u8]) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM access_session WHERE id_hash = $1")
        .bind(id_hash)
        .execute(pool)
        .await?;
    Ok(())
}
