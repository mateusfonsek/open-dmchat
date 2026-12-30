//! Automations, their flow versions and live triggers.
//!
//! Every function runs inside an Account-scoped transaction
//! ([`crate::account::begin`]) and also filters on `account_id` explicitly.

use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::{FromRow, PgConnection};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, FromRow)]
pub struct Automation {
    pub id: Uuid,
    /// The owner's label for it, if named.
    pub name: Option<String>,
    pub status: String,
    pub template_id: String,
    pub template_version: i32,
    pub toggles: Value,
    pub answers: Value,
    pub draft_flow: Option<Value>,
    /// Number of the live flow version, if published.
    pub live_version: Option<i32>,
    /// The draft differs from the live flow version (or nothing is live yet).
    pub has_unpublished_changes: bool,
    /// Post scope (`specific` or `any`) of the live trigger, if published.
    pub live_post_scope: Option<String>,
    /// Post of the live trigger when its scope is `specific`.
    pub live_media_id: Option<String>,
    /// Incremented by every save.
    pub revision: i32,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

const SELECT: &str = "SELECT a.id, a.name, a.status, a.template_id, a.template_version, a.toggles,
        a.answers, a.draft_flow, v.number AS live_version,
        (v.id IS NULL OR a.draft_flow IS DISTINCT FROM v.flow
         OR jsonb_build_object('toggles', a.toggles, 'answers', a.answers) IS DISTINCT FROM v.source
        ) AS has_unpublished_changes,
        t.post_scope AS live_post_scope, t.media_id AS live_media_id,
        a.revision, a.created_at, a.updated_at
   FROM automation a
   LEFT JOIN flow_version v ON v.account_id = a.account_id AND v.id = a.live_flow_version_id
   LEFT JOIN LATERAL (
        SELECT post_scope, media_id FROM trigger
         WHERE account_id = a.account_id AND automation_id = a.id
         ORDER BY created_at LIMIT 1
   ) t ON true";

pub struct NewAutomation<'a> {
    pub template_id: &'a str,
    pub template_version: i32,
    pub toggles: &'a Value,
    pub answers: &'a Value,
}

pub async fn create(
    conn: &mut PgConnection,
    account_id: Uuid,
    new: NewAutomation<'_>,
    now: DateTime<Utc>,
) -> sqlx::Result<Uuid> {
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO automation (id, account_id, template_id, template_version, toggles, answers,
                                 created_at, updated_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $7)",
    )
    .bind(id)
    .bind(account_id)
    .bind(new.template_id)
    .bind(new.template_version)
    .bind(new.toggles)
    .bind(new.answers)
    .bind(now)
    .execute(conn)
    .await?;
    Ok(id)
}

/// The Account's automations, newest first.
pub async fn list(conn: &mut PgConnection, account_id: Uuid) -> sqlx::Result<Vec<Automation>> {
    sqlx::query_as(&format!(
        "{SELECT} WHERE a.account_id = $1 ORDER BY a.created_at DESC, a.id"
    ))
    .bind(account_id)
    .fetch_all(conn)
    .await
}

pub async fn find(
    conn: &mut PgConnection,
    account_id: Uuid,
    id: Uuid,
) -> sqlx::Result<Option<Automation>> {
    sqlx::query_as(&format!("{SELECT} WHERE a.account_id = $1 AND a.id = $2"))
        .bind(account_id)
        .bind(id)
        .fetch_optional(conn)
        .await
}

/// Loads an automation and locks it until the transaction ends, so saves and
/// publishes of the same automation are serialised and a publish compiles the
/// exact draft it freezes.
pub async fn find_for_update(
    conn: &mut PgConnection,
    account_id: Uuid,
    id: Uuid,
) -> sqlx::Result<Option<Automation>> {
    let locked: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM automation WHERE account_id = $1 AND id = $2 FOR UPDATE",
    )
    .bind(account_id)
    .bind(id)
    .fetch_optional(&mut *conn)
    .await?;
    match locked {
        Some(_) => find(conn, account_id, id).await,
        None => Ok(None),
    }
}

/// Saves the form and its rendered draft flow. Never touches the live
/// version. Returns `false` when the automation does not exist.
pub async fn save_draft(
    conn: &mut PgConnection,
    account_id: Uuid,
    id: Uuid,
    toggles: &Value,
    answers: &Value,
    draft_flow: &Value,
    now: DateTime<Utc>,
) -> sqlx::Result<bool> {
    let result = sqlx::query(
        "UPDATE automation SET toggles = $3, answers = $4, draft_flow = $5, updated_at = $6,
                revision = revision + 1
          WHERE account_id = $1 AND id = $2",
    )
    .bind(account_id)
    .bind(id)
    .bind(toggles)
    .bind(answers)
    .bind(draft_flow)
    .bind(now)
    .execute(conn)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Names an automation, or clears its name. The name is a label outside the
/// form: the draft, what is live and the revision stay as they are. Returns
/// `false` when the automation does not exist.
pub async fn rename(
    conn: &mut PgConnection,
    account_id: Uuid,
    id: Uuid,
    name: Option<&str>,
    now: DateTime<Utc>,
) -> sqlx::Result<bool> {
    let result = sqlx::query(
        "UPDATE automation SET name = $3, updated_at = $4 WHERE account_id = $1 AND id = $2",
    )
    .bind(account_id)
    .bind(id)
    .bind(name)
    .bind(now)
    .execute(conn)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// A comment trigger as stored.
#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct CommentTriggerRow {
    pub id: Uuid,
    pub automation_id: Uuid,
    /// The published version a run started by this trigger follows.
    pub flow_version_id: Uuid,
    pub post_scope: String,
    pub media_id: Option<String>,
    pub keywords: Vec<String>,
    pub exclude_keywords: Vec<String>,
    pub include_replies: bool,
}

/// Publishes the draft: freezes `flow` into a new flow version, makes it the
/// live one, replaces the live triggers (bound to that version) and marks the
/// automation active, all in the caller's transaction. Call it after
/// [`find_for_update`]. Returns the new version number.
pub async fn publish(
    conn: &mut PgConnection,
    account_id: Uuid,
    id: Uuid,
    flow: &Value,
    trigger: &CommentTriggerRow,
    now: DateTime<Utc>,
) -> sqlx::Result<i32> {
    // Serialise concurrent publishes of the same automation.
    sqlx::query("SELECT 1 FROM automation WHERE account_id = $1 AND id = $2 FOR UPDATE")
        .bind(account_id)
        .bind(id)
        .fetch_one(&mut *conn)
        .await?;
    let version_id = Uuid::new_v4();
    let number: i32 = sqlx::query_scalar(
        "INSERT INTO flow_version (id, account_id, automation_id, number, flow, source, created_at)
         SELECT $1, $2, $3, coalesce(max(number), 0) + 1, $4,
                (SELECT jsonb_build_object('toggles', toggles, 'answers', answers)
                   FROM automation WHERE account_id = $2 AND id = $3),
                $5
           FROM flow_version WHERE account_id = $2 AND automation_id = $3
         RETURNING number",
    )
    .bind(version_id)
    .bind(account_id)
    .bind(id)
    .bind(flow)
    .bind(now)
    .fetch_one(&mut *conn)
    .await?;
    sqlx::query(
        "UPDATE automation SET status = 'active', live_flow_version_id = $3, updated_at = $4
          WHERE account_id = $1 AND id = $2",
    )
    .bind(account_id)
    .bind(id)
    .bind(version_id)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    sqlx::query("DELETE FROM trigger WHERE account_id = $1 AND automation_id = $2")
        .bind(account_id)
        .bind(id)
        .execute(&mut *conn)
        .await?;
    sqlx::query(
        "INSERT INTO trigger (id, account_id, automation_id, flow_version_id, kind, post_scope,
                              media_id, keywords, exclude_keywords, include_replies, created_at)
         VALUES ($1, $2, $3, $10, 'comment', $4, $5, $6, $7, $8, $9)",
    )
    .bind(Uuid::new_v4())
    .bind(account_id)
    .bind(id)
    .bind(&trigger.post_scope)
    .bind(&trigger.media_id)
    .bind(&trigger.keywords)
    .bind(&trigger.exclude_keywords)
    .bind(trigger.include_replies)
    .bind(now)
    .bind(version_id)
    .execute(&mut *conn)
    .await?;
    Ok(number)
}

/// Comment triggers of active automations, newest automation first.
pub async fn live_comment_triggers(
    conn: &mut PgConnection,
    account_id: Uuid,
) -> sqlx::Result<Vec<CommentTriggerRow>> {
    sqlx::query_as(
        "SELECT t.id, t.automation_id, t.flow_version_id, t.post_scope, t.media_id, t.keywords, t.exclude_keywords,
                t.include_replies
           FROM trigger t
           JOIN automation a ON a.account_id = t.account_id AND a.id = t.automation_id
          WHERE t.account_id = $1 AND t.kind = 'comment' AND a.status = 'active'
            AND a.live_flow_version_id IS NOT NULL
          ORDER BY a.created_at DESC, a.id, t.created_at",
    )
    .bind(account_id)
    .fetch_all(conn)
    .await
}

/// The flow of a published (immutable) flow version.
pub async fn flow_version(
    conn: &mut PgConnection,
    account_id: Uuid,
    id: Uuid,
) -> sqlx::Result<Option<Value>> {
    sqlx::query_scalar("SELECT flow FROM flow_version WHERE account_id = $1 AND id = $2")
        .bind(account_id)
        .bind(id)
        .fetch_optional(conn)
        .await
}

// ---- Lifecycle: deactivate, reactivate, delete --------------------------

/// Why an automation's runs were cancelled, as stored in `run.cancel_reason`
/// and in the `error_reason` of the messages that were never sent.
pub const AUTOMATION_DEACTIVATED: &str = "automation_deactivated";
pub const AUTOMATION_DELETED: &str = "automation_deleted";

/// Sets the status of an automation. Call it after [`find_for_update`].
/// The live triggers stay in place: [`live_comment_triggers`] only returns
/// those of active automations, so reactivating restores them as they were.
/// Bumps the revision, so a publish prepared before the change (naming the
/// old revision) is refused.
pub async fn set_status(
    conn: &mut PgConnection,
    account_id: Uuid,
    id: Uuid,
    status: &str,
    now: DateTime<Utc>,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE automation SET status = $3, updated_at = $4, revision = revision + 1
          WHERE account_id = $1 AND id = $2",
    )
    .bind(account_id)
    .bind(id)
    .bind(status)
    .bind(now)
    .execute(conn)
    .await?;
    Ok(())
}

/// Cancels the automation's active runs with `reason` and withdraws every
/// message of its runs that is still waiting in the outbox (a run that
/// completed at once may still have unsent messages), so nothing is sent for
/// the automation afterwards. Withdrawn messages are marked failed with
/// `reason`. Cancelling bumps `wait_seq`, which voids the runs' pending
/// timers (ADR-0004). Returns the number of runs cancelled.
///
/// A message whose request is already in flight stays `sending`: a delivery
/// is still recorded as sent, and a rejection is not retried.
pub async fn cancel_runs(
    conn: &mut PgConnection,
    account_id: Uuid,
    id: Uuid,
    reason: &str,
    now: DateTime<Utc>,
) -> sqlx::Result<u64> {
    let cancelled = sqlx::query(
        "UPDATE run SET status = 'cancelled', cancel_reason = $3, wait_seq = wait_seq + 1,
                updated_at = $4, ended_at = $4
          WHERE account_id = $1 AND automation_id = $2
            AND status IN ('running', 'waiting_question', 'waiting_delay')",
    )
    .bind(account_id)
    .bind(id)
    .bind(reason)
    .bind(now)
    .execute(&mut *conn)
    .await?
    .rows_affected();
    crate::run::withdraw_pending_of_automation(conn, account_id, id, reason).await?;
    Ok(cancelled)
}

/// Deletes an automation permanently, in the caller's transaction: its
/// active runs are cancelled first (see [`cancel_runs`]), then its outbound
/// messages, runs (with their step log), triggers, flow versions and the
/// automation itself are removed. Comments that started its runs stay
/// recorded, without a run. Call it after [`find_for_update`].
///
/// ADR-0002 keeps a flow version while a sent button payload points into it
/// *and the automation exists*; deleting the automation is the explicit end
/// of that guarantee. A tap on one of its old buttons then names a flow
/// version that no longer exists: it must be ignored and logged, never
/// treated as an error to retry.
pub async fn delete(
    conn: &mut PgConnection,
    account_id: Uuid,
    id: Uuid,
    now: DateTime<Utc>,
) -> sqlx::Result<()> {
    cancel_runs(conn, account_id, id, AUTOMATION_DELETED, now).await?;
    // A message in flight outlives its run (the foreign key clears `run_id`):
    // its delivery must still reach the sent-message ledger, or its echo
    // would be taken for a human reply.
    sqlx::query(
        "DELETE FROM outbound_message
          WHERE account_id = $1 AND status <> 'sending'
            AND run_id IN (SELECT id FROM run WHERE account_id = $1 AND automation_id = $2)",
    )
    .bind(account_id)
    .bind(id)
    .execute(&mut *conn)
    .await?;
    // Runs reference their flow version without a cascade: they go first.
    // Their step executions cascade; comment events keep a null run.
    sqlx::query("DELETE FROM run WHERE account_id = $1 AND automation_id = $2")
        .bind(account_id)
        .bind(id)
        .execute(&mut *conn)
        .await?;
    // Triggers and flow versions cascade from the automation.
    sqlx::query("DELETE FROM automation WHERE account_id = $1 AND id = $2")
        .bind(account_id)
        .bind(id)
        .execute(conn)
        .await?;
    Ok(())
}

/// Share-locks the automation until the transaction ends and tells whether
/// it is still active. Routing calls it before starting a run of the
/// automation it picked from [`live_comment_triggers`]: a deactivation or
/// deletion committed since then answers `false` (route again without it),
/// and one not yet committed waits until the run is committed, then cancels
/// or deletes it.
pub async fn lock_if_active(
    conn: &mut PgConnection,
    account_id: Uuid,
    id: Uuid,
) -> sqlx::Result<bool> {
    let found: Option<i32> = sqlx::query_scalar(
        "SELECT 1 FROM automation WHERE account_id = $1 AND id = $2 AND status = 'active'
            FOR SHARE",
    )
    .bind(account_id)
    .bind(id)
    .fetch_optional(conn)
    .await?;
    Ok(found.is_some())
}
