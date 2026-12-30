//! Activity: what an automation did, read from its runs, their step log and
//! their outbound messages.
//!
//! Every function runs inside an Account-scoped transaction
//! ([`crate::account::begin`]) and also filters on `account_id` explicitly.
//! Reasons (`cancel_reason`, `error`, `error_reason`) are returned as stored;
//! turning them into readable text is the front end's job.

use chrono::{DateTime, Utc};
use sqlx::{Connection, FromRow, PgConnection};
use uuid::Uuid;

/// The contact's username on the run's channel account (the oldest identity
/// when a contact has several).
const USERNAME: &str = "(SELECT ci.username FROM contact_identity ci
          WHERE ci.account_id = r.account_id AND ci.contact_id = r.contact_id
          ORDER BY ci.created_at, ci.id LIMIT 1) AS username";

/// One line of an automation's Activity.
#[derive(Debug, Clone, FromRow)]
pub struct RunSummary {
    pub id: Uuid,
    pub status: String,
    /// Set when a comment started the run; a tap started it otherwise.
    pub origin_comment_id: Option<String>,
    pub cancel_reason: Option<String>,
    pub error: Option<String>,
    pub username: Option<String>,
    /// Outbound messages of the run that ended without being sent.
    pub failed_messages: i64,
    /// Outbound messages Instagram may or may not have received
    /// ([`crate::run::DELIVERY_UNKNOWN`]).
    pub unknown_messages: i64,
    pub created_at: DateTime<Utc>,
    pub ended_at: Option<DateTime<Utc>>,
}

/// Position in an automation's Activity: the last run of the previous page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cursor {
    pub created_at: DateTime<Utc>,
    pub id: Uuid,
}

/// Up to `limit` runs of the automation, newest first, strictly after
/// `after` in that order.
pub async fn runs(
    conn: &mut PgConnection,
    account_id: Uuid,
    automation_id: Uuid,
    after: Option<Cursor>,
    limit: i64,
) -> sqlx::Result<Vec<RunSummary>> {
    sqlx::query_as(&format!(
        "SELECT r.id, r.status, r.origin_comment_id, r.cancel_reason, r.error, {USERNAME},
                (SELECT count(*) FROM outbound_message m
                  WHERE m.account_id = r.account_id AND m.run_id = r.id
                    AND m.status = 'failed'
                    AND coalesce(m.error_reason, '') <> ALL ($6)) AS failed_messages,
                (SELECT count(*) FROM outbound_message m
                  WHERE m.account_id = r.account_id AND m.run_id = r.id
                    AND m.status = 'failed'
                    AND m.error_reason = ANY ($6)) AS unknown_messages,
                r.created_at, r.ended_at
           FROM run r
          WHERE r.account_id = $1 AND r.automation_id = $2
            AND ($3::timestamptz IS NULL OR (r.created_at, r.id) < ($3, $4))
          ORDER BY r.created_at DESC, r.id DESC
          LIMIT $5"
    ))
    .bind(account_id)
    .bind(automation_id)
    .bind(after.map(|c| c.created_at))
    .bind(after.map(|c| c.id))
    .bind(limit)
    .bind(&crate::run::DELIVERY_UNKNOWN[..])
    .fetch_all(conn)
    .await
}

#[derive(Debug, Clone, FromRow)]
pub struct RunDetail {
    pub id: Uuid,
    pub status: String,
    /// Set when a comment started the run; a tap started it otherwise.
    pub origin_comment_id: Option<String>,
    pub cancel_reason: Option<String>,
    pub error: Option<String>,
    pub username: Option<String>,
    /// Number of the flow version the run follows.
    pub flow_version: i32,
    /// Text of the comment that started the run, if one did.
    pub comment_text: Option<String>,
    pub created_at: DateTime<Utc>,
    pub ended_at: Option<DateTime<Utc>>,
}

/// The run, if it belongs to the automation.
pub async fn run(
    conn: &mut PgConnection,
    account_id: Uuid,
    automation_id: Uuid,
    run_id: Uuid,
) -> sqlx::Result<Option<RunDetail>> {
    sqlx::query_as(&format!(
        "SELECT r.id, r.status, r.origin_comment_id, r.cancel_reason, r.error, {USERNAME},
                v.number AS flow_version,
                (SELECT c.text FROM comment_event c
                  WHERE c.account_id = r.account_id AND c.comment_id = r.origin_comment_id
                ) AS comment_text,
                r.created_at, r.ended_at
           FROM run r
           JOIN flow_version v ON v.account_id = r.account_id AND v.id = r.flow_version_id
          WHERE r.account_id = $1 AND r.automation_id = $2 AND r.id = $3"
    ))
    .bind(account_id)
    .bind(automation_id)
    .bind(run_id)
    .fetch_optional(conn)
    .await
}

#[derive(Debug, Clone, FromRow)]
pub struct Step {
    pub node_id: Uuid,
    pub node_type: String,
    pub created_at: DateTime<Utc>,
}

/// The steps the run executed, in order.
pub async fn steps(
    conn: &mut PgConnection,
    account_id: Uuid,
    run_id: Uuid,
) -> sqlx::Result<Vec<Step>> {
    sqlx::query_as(
        "SELECT node_id, node_type, created_at FROM step_execution
          WHERE account_id = $1 AND run_id = $2 ORDER BY id",
    )
    .bind(account_id)
    .bind(run_id)
    .fetch_all(conn)
    .await
}

#[derive(Debug, Clone, FromRow)]
pub struct Message {
    pub id: Uuid,
    pub node_id: Option<Uuid>,
    pub kind: String,
    pub status: String,
    /// The text sent (messages and public replies).
    pub text: Option<String>,
    pub error_code: Option<i64>,
    pub error_subcode: Option<i64>,
    pub error_reason: Option<String>,
    pub created_at: DateTime<Utc>,
    pub sent_at: Option<DateTime<Utc>>,
}

/// The run's outbound messages and comment actions, in the order they were
/// queued.
pub async fn messages(
    conn: &mut PgConnection,
    account_id: Uuid,
    run_id: Uuid,
) -> sqlx::Result<Vec<Message>> {
    sqlx::query_as(
        "SELECT id, node_id, kind, status, content ->> 'text' AS text, error_code,
                error_subcode, error_reason, created_at, sent_at
           FROM outbound_message
          WHERE account_id = $1 AND run_id = $2
          -- Keys of one call end in the effect index; shorter first keeps 10 after 9.
          ORDER BY created_at, length(idempotency_key), idempotency_key",
    )
    .bind(account_id)
    .bind(run_id)
    .fetch_all(conn)
    .await
}

/// A comment or tap that a safety rule or an inactive automation held back.
#[derive(Debug, Clone, FromRow)]
pub struct HeldEvent {
    pub id: Uuid,
    /// `comment` or `tap`.
    pub kind: String,
    pub contact_id: Uuid,
    pub username: Option<String>,
    /// The comment's text; taps have none.
    pub text: Option<String>,
    pub hold_reason: String,
    pub received_at: DateTime<Utc>,
    /// Set while the contact is still paused.
    pub paused_until: Option<DateTime<Utc>>,
}

/// Up to `limit` held events of the Account, newest first, strictly after
/// `after` (its `created_at` is the event's `received_at`) in that order.
/// Taps with an invalid payload are noise from outside: they are left out, and
/// so is what was cleared or expired. `paused_only` keeps the events of
/// contacts that are still paused.
pub async fn held_events(
    conn: &mut PgConnection,
    account_id: Uuid,
    after: Option<Cursor>,
    limit: i64,
    paused_only: bool,
    now: DateTime<Utc>,
) -> sqlx::Result<Vec<HeldEvent>> {
    // Each side is limited on its own, so both are read from their index.
    sqlx::query_as(&format!(
        "SELECT r.id, r.kind, r.contact_id, {USERNAME}, r.text, r.hold_reason, r.received_at,
                CASE WHEN c.paused_until > $5 THEN c.paused_until END AS paused_until
           FROM ((SELECT id, account_id, contact_id, 'comment' AS kind, text, hold_reason,
                         received_at
                    FROM comment_event
                   WHERE account_id = $1 AND hold_reason IS NOT NULL AND cleared_at IS NULL
                     AND (NOT $6 OR contact_id IN (SELECT id FROM contact
                           WHERE account_id = $1 AND paused_until > $5))
                     AND ($2::timestamptz IS NULL OR (received_at, id) < ($2, $3))
                   ORDER BY received_at DESC, id DESC LIMIT $4)
                 UNION ALL
                 (SELECT id, account_id, contact_id, 'tap', NULL, hold_reason, received_at
                    FROM message_event
                   WHERE account_id = $1 AND hold_reason IS NOT NULL
                     AND hold_reason <> 'invalid_payload' AND cleared_at IS NULL
                     AND (NOT $6 OR contact_id IN (SELECT id FROM contact
                           WHERE account_id = $1 AND paused_until > $5))
                     AND ($2::timestamptz IS NULL OR (received_at, id) < ($2, $3))
                   ORDER BY received_at DESC, id DESC LIMIT $4)) r
           JOIN contact c ON c.account_id = r.account_id AND c.id = r.contact_id
          ORDER BY r.received_at DESC, r.id DESC
          LIMIT $4"
    ))
    .bind(account_id)
    .bind(after.map(|c| c.created_at))
    .bind(after.map(|c| c.id))
    .bind(limit)
    .bind(now)
    .bind(paused_only)
    .fetch_all(conn)
    .await
}

/// How many contacts with listed held events are paused now.
pub async fn paused_contacts(
    conn: &mut PgConnection,
    account_id: Uuid,
    now: DateTime<Utc>,
) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "SELECT count(*) FROM contact c
          WHERE c.account_id = $1 AND c.paused_until > $2
            AND (EXISTS (SELECT 1 FROM comment_event e
                          WHERE e.account_id = $1 AND e.contact_id = c.id
                            AND e.hold_reason IS NOT NULL AND e.cleared_at IS NULL)
              OR EXISTS (SELECT 1 FROM message_event e
                          WHERE e.account_id = $1 AND e.contact_id = c.id
                            AND e.hold_reason IS NOT NULL AND e.hold_reason <> 'invalid_payload'
                            AND e.cleared_at IS NULL))",
    )
    .bind(account_id)
    .bind(now)
    .fetch_one(conn)
    .await
}

/// Takes the Account's held events off the list, except those of contacts
/// that are paused. See [`clear_events`].
pub async fn clear_held_events(
    conn: &mut PgConnection,
    account_id: Uuid,
    now: DateTime<Utc>,
) -> sqlx::Result<u64> {
    clear_events(conn, Some(account_id), None, now).await
}

/// System code (retention): takes the held events of every Account received
/// before `cutoff` off the list, except those of contacts that are paused.
pub async fn expire_held_before(
    conn: &mut PgConnection,
    cutoff: DateTime<Utc>,
    now: DateTime<Utc>,
) -> sqlx::Result<u64> {
    let mut tx = conn.begin().await?;
    sqlx::query("SELECT set_config('app.retention_purge', 'on', true)")
        .execute(&mut *tx)
        .await?;
    let expired = clear_events(&mut tx, None, Some(cutoff), now).await?;
    sqlx::query("SELECT set_config('app.retention_purge', '', true)")
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(expired)
}

/// Clears held events and erases their comments' text. The rows stay: their
/// platform ids keep a repeated delivery from being handled again (ADR-0009).
async fn clear_events(
    conn: &mut PgConnection,
    account_id: Option<Uuid>,
    cutoff: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
) -> sqlx::Result<u64> {
    let mut cleared = 0;
    for (table, erase) in [("comment_event", ", text = ''"), ("message_event", "")] {
        cleared += sqlx::query(&format!(
            "UPDATE {table} e SET cleared_at = $3{erase}
              WHERE ($1::uuid IS NULL OR e.account_id = $1)
                AND ($2::timestamptz IS NULL OR e.received_at < $2)
                AND e.hold_reason IS NOT NULL AND e.hold_reason <> 'invalid_payload'
                AND e.cleared_at IS NULL
                AND NOT EXISTS (SELECT 1 FROM contact c
                                 WHERE c.account_id = e.account_id AND c.id = e.contact_id
                                   AND c.paused_until > $3)"
        ))
        .bind(account_id)
        .bind(cutoff)
        .bind(now)
        .execute(&mut *conn)
        .await?
        .rows_affected();
    }
    Ok(cleared)
}
