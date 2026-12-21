//! The ledger of sent messages: platform message ids of DMChat's own sends,
//! written by the database when an outbound message is recorded as sent and
//! kept when its automation is deleted. Purged after 30 days. Echo matching
//! reads it through `run::is_our_send` / `run::classify_echo`.

use chrono::{DateTime, Utc};
use sqlx::{Connection, PgConnection};

/// System code (retention): deletes ledger entries of every Account sent
/// before `cutoff`; returns how many.
pub async fn purge_sent_before(
    conn: &mut PgConnection,
    cutoff: DateTime<Utc>,
) -> sqlx::Result<u64> {
    let mut tx = conn.begin().await?;
    sqlx::query("SELECT set_config('app.retention_purge', 'on', true)")
        .execute(&mut *tx)
        .await?;
    let purged = sqlx::query("DELETE FROM sent_message WHERE sent_at < $1")
        .bind(cutoff)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    sqlx::query("SELECT set_config('app.retention_purge', '', true)")
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(purged)
}
