//! Runs, their step log and the outbox (ADR-0009: committed together).

use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::{FromRow, PgConnection};
use uuid::Uuid;

pub struct NewRun<'a> {
    pub automation_id: Uuid,
    pub flow_version_id: Uuid,
    pub contact_id: Uuid,
    pub status: &'a str,
    pub current_node_id: Option<Uuid>,
    pub origin_comment_id: Option<&'a str>,
    pub error: Option<&'a str>,
}

pub async fn insert(
    conn: &mut PgConnection,
    account_id: Uuid,
    run: NewRun<'_>,
    ended: bool,
    now: DateTime<Utc>,
) -> sqlx::Result<Uuid> {
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO run (id, account_id, automation_id, flow_version_id, contact_id, status,
                          current_node_id, origin_comment_id, error, created_at, updated_at, ended_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $10, CASE WHEN $11 THEN $10 END)",
    )
    .bind(id)
    .bind(account_id)
    .bind(run.automation_id)
    .bind(run.flow_version_id)
    .bind(run.contact_id)
    .bind(run.status)
    .bind(run.current_node_id)
    .bind(run.origin_comment_id)
    .bind(run.error)
    .bind(now)
    .bind(ended)
    .execute(conn)
    .await?;
    Ok(id)
}

/// Records that the comment's single private reply is spoken for (ADR-0013).
pub async fn use_private_reply(
    conn: &mut PgConnection,
    account_id: Uuid,
    run_id: Uuid,
) -> sqlx::Result<()> {
    sqlx::query("UPDATE run SET private_reply_used = true WHERE account_id = $1 AND id = $2")
        .bind(account_id)
        .bind(run_id)
        .execute(conn)
        .await?;
    Ok(())
}

pub async fn log_step(
    conn: &mut PgConnection,
    account_id: Uuid,
    run_id: Uuid,
    node_id: Uuid,
    node_type: &str,
    now: DateTime<Utc>,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO step_execution (account_id, run_id, node_id, node_type, created_at)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(account_id)
    .bind(run_id)
    .bind(node_id)
    .bind(node_type)
    .bind(now)
    .execute(conn)
    .await?;
    Ok(())
}

pub struct NewOutbound<'a> {
    pub channel_account_id: Uuid,
    pub contact_id: Uuid,
    pub run_id: Option<Uuid>,
    pub node_id: Option<Uuid>,
    /// `private_reply`, `message`, `public_reply` or `like`.
    pub kind: &'a str,
    pub idempotency_key: &'a str,
    pub comment_id: Option<&'a str>,
    pub content: Option<&'a Value>,
}

/// Adds a message to the outbox. Returns `None` when a message with the same
/// idempotency key already exists.
pub async fn enqueue_outbound(
    conn: &mut PgConnection,
    account_id: Uuid,
    message: NewOutbound<'_>,
    now: DateTime<Utc>,
) -> sqlx::Result<Option<Uuid>> {
    sqlx::query_scalar(
        "INSERT INTO outbound_message (id, account_id, channel_account_id, contact_id, run_id,
                                       node_id, kind, idempotency_key, comment_id, content, created_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
         ON CONFLICT (account_id, idempotency_key) DO NOTHING
         RETURNING id",
    )
    .bind(Uuid::new_v4())
    .bind(account_id)
    .bind(message.channel_account_id)
    .bind(message.contact_id)
    .bind(message.run_id)
    .bind(message.node_id)
    .bind(message.kind)
    .bind(message.idempotency_key)
    .bind(message.comment_id)
    .bind(message.content)
    .bind(now)
    .fetch_optional(conn)
    .await
}

#[derive(Debug, Clone, FromRow)]
pub struct Outbound {
    pub id: Uuid,
    pub channel_account_id: Uuid,
    pub contact_id: Uuid,
    pub run_id: Option<Uuid>,
    pub kind: String,
    pub comment_id: Option<String>,
    pub content: Option<Value>,
    pub status: String,
}

/// Loads an outbound message and locks it until the transaction ends, so two
/// send attempts never both see it pending.
pub async fn find_outbound_for_update(
    conn: &mut PgConnection,
    account_id: Uuid,
    id: Uuid,
) -> sqlx::Result<Option<Outbound>> {
    sqlx::query_as(
        "SELECT id, channel_account_id, contact_id, run_id, kind, comment_id, content, status
           FROM outbound_message WHERE account_id = $1 AND id = $2 FOR UPDATE",
    )
    .bind(account_id)
    .bind(id)
    .fetch_optional(conn)
    .await
}

pub async fn mark_sent(
    conn: &mut PgConnection,
    account_id: Uuid,
    id: Uuid,
    platform_message_id: Option<&str>,
    now: DateTime<Utc>,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE outbound_message SET status = 'sent', platform_message_id = $3, sent_at = $4
          WHERE account_id = $1 AND id = $2",
    )
    .bind(account_id)
    .bind(id)
    .bind(platform_message_id)
    .bind(now)
    .execute(conn)
    .await?;
    Ok(())
}

/// Records a permanent failure with a readable reason.
pub async fn mark_failed(
    conn: &mut PgConnection,
    account_id: Uuid,
    id: Uuid,
    code: Option<i64>,
    subcode: Option<i64>,
    reason: &str,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE outbound_message SET status = 'failed', error_code = $3, error_subcode = $4,
                error_reason = $5
          WHERE account_id = $1 AND id = $2",
    )
    .bind(account_id)
    .bind(id)
    .bind(code)
    .bind(subcode)
    .bind(reason)
    .execute(conn)
    .await?;
    Ok(())
}
