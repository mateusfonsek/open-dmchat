//! Inbound events recorded per Account, deduplicated on platform ids
//! (ADR-0009).

use chrono::{DateTime, Utc};
use sqlx::{FromRow, PgConnection};
use uuid::Uuid;

pub struct NewComment<'a> {
    pub channel_account_id: Uuid,
    pub contact_id: Uuid,
    pub comment_id: &'a str,
    pub media_id: &'a str,
    pub parent_id: Option<&'a str>,
    pub text: &'a str,
}

/// Records a comment. Returns `None` when the same comment was already
/// recorded for this Account (a duplicate delivery).
pub async fn insert_comment(
    conn: &mut PgConnection,
    account_id: Uuid,
    comment: NewComment<'_>,
    now: DateTime<Utc>,
) -> sqlx::Result<Option<Uuid>> {
    sqlx::query_scalar(
        "INSERT INTO comment_event (id, account_id, channel_account_id, contact_id, comment_id,
                                    media_id, parent_id, text, received_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
         ON CONFLICT (account_id, comment_id) DO NOTHING
         RETURNING id",
    )
    .bind(Uuid::new_v4())
    .bind(account_id)
    .bind(comment.channel_account_id)
    .bind(comment.contact_id)
    .bind(comment.comment_id)
    .bind(comment.media_id)
    .bind(comment.parent_id)
    .bind(comment.text)
    .bind(now)
    .fetch_optional(conn)
    .await
}

#[derive(Debug, Clone, FromRow)]
pub struct CommentEvent {
    pub id: Uuid,
    pub channel_account_id: Uuid,
    pub contact_id: Uuid,
    pub comment_id: String,
    pub media_id: String,
    pub parent_id: Option<String>,
    pub text: String,
    pub status: String,
    pub run_id: Option<Uuid>,
}

/// Loads a comment and locks it until the transaction ends.
pub async fn find_comment_for_update(
    conn: &mut PgConnection,
    account_id: Uuid,
    id: Uuid,
) -> sqlx::Result<Option<CommentEvent>> {
    sqlx::query_as(
        "SELECT id, channel_account_id, contact_id, comment_id, media_id, parent_id, text, status,
                run_id
           FROM comment_event WHERE account_id = $1 AND id = $2 FOR UPDATE",
    )
    .bind(account_id)
    .bind(id)
    .fetch_optional(conn)
    .await
}

/// Records what routing decided for a comment.
pub async fn mark_comment(
    conn: &mut PgConnection,
    account_id: Uuid,
    id: Uuid,
    status: &str,
    run_id: Option<Uuid>,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE comment_event SET status = $3, run_id = $4 WHERE account_id = $1 AND id = $2",
    )
    .bind(account_id)
    .bind(id)
    .bind(status)
    .bind(run_id)
    .execute(conn)
    .await?;
    Ok(())
}

/// Records that a comment matched a trigger but a safety rule held it back
/// (`paused`, `max_runs_per_hour`).
pub async fn hold_comment(
    conn: &mut PgConnection,
    account_id: Uuid,
    id: Uuid,
    reason: &str,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE comment_event SET status = 'recorded', hold_reason = $3
          WHERE account_id = $1 AND id = $2",
    )
    .bind(account_id)
    .bind(id)
    .bind(reason)
    .execute(conn)
    .await?;
    Ok(())
}

pub struct NewMessage<'a> {
    pub channel_account_id: Uuid,
    pub contact_id: Uuid,
    pub mid: &'a str,
    pub tap_payload: Option<&'a str>,
}

/// Records an echo or tap. Returns `None` when the
/// same message was already recorded for this Account (a duplicate delivery).
pub async fn insert_message(
    conn: &mut PgConnection,
    account_id: Uuid,
    message: NewMessage<'_>,
    now: DateTime<Utc>,
) -> sqlx::Result<Option<Uuid>> {
    sqlx::query_scalar(
        "INSERT INTO message_event (id, account_id, channel_account_id, contact_id, kind, mid,
                                    tap_payload, received_at)
         VALUES ($1, $2, $3, $4, CASE WHEN $6::text IS NULL THEN 'echo' ELSE 'tap' END, $5, $6, $7)
         ON CONFLICT (account_id, mid) DO NOTHING
         RETURNING id",
    )
    .bind(Uuid::new_v4())
    .bind(account_id)
    .bind(message.channel_account_id)
    .bind(message.contact_id)
    .bind(message.mid)
    .bind(message.tap_payload)
    .bind(now)
    .fetch_optional(conn)
    .await
}

#[derive(Debug, Clone, FromRow)]
pub struct MessageEvent {
    pub channel_account_id: Uuid,
    pub tap_payload: Option<String>,
    pub id: Uuid,
    pub contact_id: Uuid,
    pub kind: String,
    pub mid: String,
    pub status: String,
    pub received_at: DateTime<Utc>,
}

/// Loads a messaging event and locks it until the transaction ends.
pub async fn find_message_for_update(
    conn: &mut PgConnection,
    account_id: Uuid,
    id: Uuid,
) -> sqlx::Result<Option<MessageEvent>> {
    sqlx::query_as(
        "SELECT id, channel_account_id, tap_payload, contact_id, kind, mid, status, received_at
           FROM message_event WHERE account_id = $1 AND id = $2 FOR UPDATE",
    )
    .bind(account_id)
    .bind(id)
    .fetch_optional(conn)
    .await
}

/// Records what routing decided for a messaging event (`recorded`,
/// `human_reply`).
pub async fn mark_message(
    conn: &mut PgConnection,
    account_id: Uuid,
    id: Uuid,
    status: &str,
) -> sqlx::Result<()> {
    sqlx::query("UPDATE message_event SET status = $3 WHERE account_id = $1 AND id = $2")
        .bind(account_id)
        .bind(id)
        .bind(status)
        .execute(conn)
        .await?;
    Ok(())
}

/// What a tap did: `continued_run` or `started_run` with the run, or
/// `recorded` with the reason it was held back (`paused`,
/// `max_runs_per_hour`, `inactive_automation`, `invalid_payload`).
pub async fn record_tap(
    conn: &mut PgConnection,
    account_id: Uuid,
    id: Uuid,
    status: &str,
    run_id: Option<Uuid>,
    hold_reason: Option<&str>,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE message_event SET status = $3, run_id = $4, hold_reason = $5
          WHERE account_id = $1 AND id = $2",
    )
    .bind(account_id)
    .bind(id)
    .bind(status)
    .bind(run_id)
    .bind(hold_reason)
    .execute(conn)
    .await?;
    Ok(())
}

/// The comment with this platform id, e.g. the origin of a run.
pub async fn find_comment(
    conn: &mut PgConnection,
    account_id: Uuid,
    comment_id: &str,
) -> sqlx::Result<Option<CommentEvent>> {
    sqlx::query_as(
        "SELECT id, channel_account_id, contact_id, comment_id, media_id, parent_id, text, status,
                run_id
           FROM comment_event WHERE account_id = $1 AND comment_id = $2",
    )
    .bind(account_id)
    .bind(comment_id)
    .fetch_optional(conn)
    .await
}
