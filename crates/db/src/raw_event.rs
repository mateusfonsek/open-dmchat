//! Raw webhook deliveries (ADR-0009). System table: not scoped to an Account.

use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::{FromRow, PgExecutor};

/// Retention of raw events.
pub const RETENTION_DAYS: i64 = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RawEventStatus {
    /// Stored, not yet processed by the worker.
    Pending,
    /// At least one entry was addressed to a connected Account.
    Processed,
    /// No entry was addressed to a connected Account; nothing ran.
    Dropped,
}

impl RawEventStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            RawEventStatus::Pending => "pending",
            RawEventStatus::Processed => "processed",
            RawEventStatus::Dropped => "dropped",
        }
    }

    fn parse(value: &str) -> Self {
        match value {
            "pending" => RawEventStatus::Pending,
            "processed" => RawEventStatus::Processed,
            "dropped" => RawEventStatus::Dropped,
            other => panic!("unknown raw event status {other:?}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RawEvent {
    pub id: i64,
    pub channel: String,
    pub payload: Value,
    pub status: RawEventStatus,
    pub received_at: DateTime<Utc>,
    pub processed_at: Option<DateTime<Utc>>,
}

#[derive(FromRow)]
struct Row {
    id: i64,
    channel: String,
    payload: Value,
    status: String,
    received_at: DateTime<Utc>,
    processed_at: Option<DateTime<Utc>>,
}

impl From<Row> for RawEvent {
    fn from(row: Row) -> Self {
        RawEvent {
            id: row.id,
            channel: row.channel,
            payload: row.payload,
            status: RawEventStatus::parse(&row.status),
            received_at: row.received_at,
            processed_at: row.processed_at,
        }
    }
}

const COLUMNS: &str = "id, channel, payload, status, received_at, processed_at";

/// Stores a delivery and returns its id.
pub async fn insert<'e>(
    executor: impl PgExecutor<'e>,
    channel: &str,
    payload: &Value,
    received_at: DateTime<Utc>,
) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "INSERT INTO raw_event (channel, payload, received_at) VALUES ($1, $2, $3) RETURNING id",
    )
    .bind(channel)
    .bind(payload)
    .bind(received_at)
    .fetch_one(executor)
    .await
}

pub async fn find<'e>(executor: impl PgExecutor<'e>, id: i64) -> sqlx::Result<Option<RawEvent>> {
    let row: Option<Row> =
        sqlx::query_as(&format!("SELECT {COLUMNS} FROM raw_event WHERE id = $1"))
            .bind(id)
            .fetch_optional(executor)
            .await?;
    Ok(row.map(Into::into))
}

/// Loads a raw event and locks its row until the transaction ends, so two
/// handlers of the same delivery never both see it pending.
pub async fn find_for_update<'e>(
    executor: impl PgExecutor<'e>,
    id: i64,
) -> sqlx::Result<Option<RawEvent>> {
    let row: Option<Row> = sqlx::query_as(&format!(
        "SELECT {COLUMNS} FROM raw_event WHERE id = $1 FOR UPDATE"
    ))
    .bind(id)
    .fetch_optional(executor)
    .await?;
    Ok(row.map(Into::into))
}

/// All raw events, oldest first. Meant for tests and debugging tools.
pub async fn list<'e>(executor: impl PgExecutor<'e>) -> sqlx::Result<Vec<RawEvent>> {
    let rows: Vec<Row> = sqlx::query_as(&format!("SELECT {COLUMNS} FROM raw_event ORDER BY id"))
        .fetch_all(executor)
        .await?;
    Ok(rows.into_iter().map(Into::into).collect())
}

/// Records the outcome of processing.
pub async fn mark<'e>(
    executor: impl PgExecutor<'e>,
    id: i64,
    status: RawEventStatus,
    at: DateTime<Utc>,
) -> sqlx::Result<()> {
    sqlx::query("UPDATE raw_event SET status = $2, processed_at = $3 WHERE id = $1")
        .bind(id)
        .bind(status.as_str())
        .bind(at)
        .execute(executor)
        .await?;
    Ok(())
}

/// Deletes raw events received before `cutoff`; returns how many.
pub async fn purge_received_before<'e>(
    executor: impl PgExecutor<'e>,
    cutoff: DateTime<Utc>,
) -> sqlx::Result<u64> {
    let result = sqlx::query("DELETE FROM raw_event WHERE received_at < $1")
        .bind(cutoff)
        .execute(executor)
        .await?;
    Ok(result.rows_affected())
}
