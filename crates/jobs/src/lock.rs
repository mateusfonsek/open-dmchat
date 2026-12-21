use sqlx::PgConnection;
use uuid::Uuid;

/// Partition key serialising all inbound and engine work of one contact.
pub fn contact_partition_key(account_id: Uuid, contact_id: Uuid) -> String {
    format!("contact:{account_id}:{contact_id}")
}

/// Takes the transaction-scoped advisory lock of a partition
/// (`pg_try_advisory_xact_lock`). Returns `false` when another transaction
/// holds it; the caller should then [`reschedule`](crate::reschedule) the job.
///
/// Must be called inside a transaction: the lock is released at commit or
/// rollback.
pub async fn try_lock_partition(
    conn: &mut PgConnection,
    partition_key: &str,
) -> sqlx::Result<bool> {
    sqlx::query_scalar("SELECT pg_try_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(partition_key)
        .fetch_one(conn)
        .await
}

/// Takes the transaction-scoped advisory lock of a partition, waiting for it
/// (`pg_advisory_xact_lock`). For a job that already holds the head of its
/// partition and must not lose work it did outside the transaction.
pub async fn lock_partition(conn: &mut PgConnection, partition_key: &str) -> sqlx::Result<()> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(partition_key)
        .execute(conn)
        .await?;
    Ok(())
}
