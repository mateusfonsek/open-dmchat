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
    /// Visit counts of conditions (`{"<node id>": <count>}`); `None` for none.
    pub visits: Option<&'a Value>,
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
                          current_node_id, origin_comment_id, error, created_at, updated_at, ended_at,
                          visits)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $10, CASE WHEN $11 THEN $10 END,
                 coalesce($12, '{}'::jsonb))",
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
    .bind(run.visits)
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
    pub sending_job_id: Option<i64>,
    pub grant_rejected: bool,
    /// When Meta first throttled this message; reset by nothing, so the
    /// throttle budget covers the whole wait.
    pub throttled_since: Option<DateTime<Utc>>,
    pub throttle_count: i32,
}

/// Loads an outbound message and locks it until the transaction ends, so two
/// send attempts never both see it pending.
pub async fn find_outbound_for_update(
    conn: &mut PgConnection,
    account_id: Uuid,
    id: Uuid,
) -> sqlx::Result<Option<Outbound>> {
    sqlx::query_as(
        "SELECT id, channel_account_id, contact_id, run_id, kind, comment_id, content, status, sending_job_id, grant_rejected,
                throttled_since, throttle_count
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
        "UPDATE outbound_message SET status = 'sent', error_reason = NULL, platform_message_id = $3, sent_at = $4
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

/// Failure reasons recorded when Instagram may have received the message:
/// the request went out but its answer was lost. Activity shows these as
/// "delivery unknown", never as "not sent".
pub const DELIVERY_UNKNOWN_AFTER_INTERRUPTED_SEND: &str = "delivery unknown after interrupted send";
pub const DELIVERY_UNKNOWN_AFTER_TRANSPORT_ERROR: &str = "delivery unknown after transport error";
pub const DELIVERY_UNKNOWN: [&str; 2] = [
    DELIVERY_UNKNOWN_AFTER_INTERRUPTED_SEND,
    DELIVERY_UNKNOWN_AFTER_TRANSPORT_ERROR,
];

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

/// Statuses of an active run (at most one per contact, ADR-0003).
const ACTIVE: &str = "('running', 'waiting_question', 'waiting_delay')";

/// The contact's active run, if any.
pub async fn active_for_contact(
    conn: &mut PgConnection,
    account_id: Uuid,
    contact_id: Uuid,
) -> sqlx::Result<Option<Uuid>> {
    sqlx::query_scalar(&format!(
        "SELECT id FROM run WHERE account_id = $1 AND contact_id = $2 AND status IN {ACTIVE}"
    ))
    .bind(account_id)
    .bind(contact_id)
    .fetch_optional(conn)
    .await
}

/// Cancels the contact's active run with `reason` (`superseded`,
/// `human_reply`, ...). Bumps `wait_seq`, so its pending timers do nothing
/// (ADR-0004). Returns the cancelled run.
pub async fn cancel_active(
    conn: &mut PgConnection,
    account_id: Uuid,
    contact_id: Uuid,
    reason: &str,
    now: DateTime<Utc>,
) -> sqlx::Result<Option<Uuid>> {
    sqlx::query_scalar(&format!(
        "UPDATE run SET status = 'cancelled', cancel_reason = $3, wait_seq = wait_seq + 1,
                        updated_at = $4, ended_at = $4
          WHERE account_id = $1 AND contact_id = $2 AND status IN {ACTIVE}
         RETURNING id"
    ))
    .bind(account_id)
    .bind(contact_id)
    .bind(reason)
    .bind(now)
    .fetch_optional(conn)
    .await
}

/// Runs started for the contact since `since` (any outcome).
pub async fn count_since(
    conn: &mut PgConnection,
    account_id: Uuid,
    contact_id: Uuid,
    since: DateTime<Utc>,
) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "SELECT count(*) FROM run WHERE account_id = $1 AND contact_id = $2 AND created_at > $3",
    )
    .bind(account_id)
    .bind(contact_id)
    .bind(since)
    .fetch_one(conn)
    .await
}

/// Final outbound statuses: a message in any other status may still be
/// delivered. Keep in sync with `outbound_message_contact_unsettled_idx`.
pub const OUTBOUND_TERMINAL: &str = "('sent', 'failed')";

/// SQL predicate: `$2` (a platform message id) is one of DMChat's recorded
/// sends for Account `$1`. The single place that answers "was this message
/// sent by DMChat?". It reads the sent-message ledger, which the database
/// writes in the same transaction that records a send as sent and which
/// outlives a deleted automation's outbox rows (purged after 30 days).
const OUR_SEND: &str = "EXISTS (SELECT 1 FROM sent_message
                                 WHERE account_id = $1 AND platform_message_id = $2)";

/// Whether `platform_message_id` is one of DMChat's recorded sends.
pub async fn is_our_send(
    conn: &mut PgConnection,
    account_id: Uuid,
    platform_message_id: &str,
) -> sqlx::Result<bool> {
    sqlx::query_scalar(&format!("SELECT {OUR_SEND}"))
        .bind(account_id)
        .bind(platform_message_id)
        .fetch_one(conn)
        .await
}

/// What an echo is, as far as the outbox can tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EchoMatch {
    /// One of DMChat's recorded sends.
    Ours,
    /// Not matched yet, but the contact has a direct message that may be on
    /// its way (see [`classify_echo`]): decide later.
    Unsettled,
    /// Matches none of DMChat's sends.
    Unknown,
}

/// Classifies the echo `platform_message_id` sent to `contact_id`.
///
/// One statement, so one snapshot: a send that commits while this runs is
/// seen either as unsettled or as matched, never as neither (two separate
/// queries could miss it in between and misread our own echo as a human
/// reply).
///
/// Unsettled means the contact has a direct message (private replies
/// included; comment actions produce no echo) that is not final yet, or that
/// was recorded as sent after `sent_since` without a platform message id, so
/// its echo cannot be matched.
pub async fn classify_echo(
    conn: &mut PgConnection,
    account_id: Uuid,
    contact_id: Uuid,
    platform_message_id: &str,
    sent_since: DateTime<Utc>,
) -> sqlx::Result<EchoMatch> {
    let (ours, unsettled): (bool, bool) = sqlx::query_as(&format!(
        "SELECT {OUR_SEND},
                EXISTS (SELECT 1 FROM outbound_message
                         WHERE account_id = $1 AND contact_id = $3
                           AND kind IN ('private_reply', 'message')
                           AND (status NOT IN {OUTBOUND_TERMINAL}
                                OR (status = 'sent' AND platform_message_id IS NULL
                                    AND sent_at >= $4)))"
    ))
    .bind(account_id)
    .bind(platform_message_id)
    .bind(contact_id)
    .bind(sent_since)
    .fetch_one(conn)
    .await?;
    Ok(match (ours, unsettled) {
        (true, _) => EchoMatch::Ours,
        (false, true) => EchoMatch::Unsettled,
        (false, false) => EchoMatch::Unknown,
    })
}

/// Withdraws the contact's outbound messages that are still pending, so they
/// are never delivered: they become `failed` with `error_reason = reason`
/// (`human_reply`, `superseded`). With `runs_only`, only messages of runs are
/// withdrawn. For requests already in flight the reason prevents retries.
pub async fn withdraw_pending(
    conn: &mut PgConnection,
    account_id: Uuid,
    contact_id: Uuid,
    reason: &str,
    runs_only: bool,
) -> sqlx::Result<u64> {
    let result = sqlx::query(&format!(
        "{WITHDRAW_PENDING} AND contact_id = $2 AND (NOT $4 OR run_id IS NOT NULL)"
    ))
    .bind(account_id)
    .bind(contact_id)
    .bind(reason)
    .bind(runs_only)
    .execute(conn)
    .await?;
    Ok(result.rows_affected())
}

/// Withdraws, like [`withdraw_pending`], the pending messages of every run
/// of an automation (`automation_deactivated`, `automation_deleted`),
/// including runs that already ended: a run that completed at once may
/// still have messages waiting.
pub async fn withdraw_pending_of_automation(
    conn: &mut PgConnection,
    account_id: Uuid,
    automation_id: Uuid,
    reason: &str,
) -> sqlx::Result<u64> {
    let result = sqlx::query(&format!(
        "{WITHDRAW_PENDING}
            AND run_id IN (SELECT id FROM run WHERE account_id = $1 AND automation_id = $2)"
    ))
    .bind(account_id)
    .bind(automation_id)
    .bind(reason)
    .execute(conn)
    .await?;
    Ok(result.rows_affected())
}

/// Marks not-yet-final outbound messages of Account `$1` failed with reason
/// `$3`; callers add the scope.
///
/// Withdraw reservations immediately. Once dispatched, leave the message
/// unsettled for echo matching. A success clears the withdrawal reason,
/// while a rejection must honor it instead of returning to pending.
const WITHDRAW_PENDING: &str = "UPDATE outbound_message
          SET status = CASE WHEN request_started THEN 'sending' ELSE 'failed' END,
              error_reason = $3
          WHERE account_id = $1 AND status IN ('pending', 'sending') AND error_reason IS NULL";

/// Stops a run that was just computed but whose effects are not applied
/// (a loop guard): it is recorded as cancelled with `reason`, whatever status
/// the engine gave it. Bumps `wait_seq` like [`cancel_active`].
pub async fn stop(
    conn: &mut PgConnection,
    account_id: Uuid,
    run_id: Uuid,
    reason: &str,
    now: DateTime<Utc>,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE run SET status = 'cancelled', cancel_reason = $3, wait_seq = wait_seq + 1,
                        updated_at = $4, ended_at = $4
          WHERE account_id = $1 AND id = $2",
    )
    .bind(account_id)
    .bind(run_id)
    .bind(reason)
    .bind(now)
    .execute(conn)
    .await?;
    Ok(())
}

/// Reserve before HTTP. Only the owning job can report an interrupted send.
pub async fn reserve_send(
    conn: &mut PgConnection,
    account_id: Uuid,
    id: Uuid,
    job_id: i64,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE outbound_message SET status='sending', sending_job_id=$3
                 WHERE account_id=$1 AND id=$2",
    )
    .bind(account_id)
    .bind(id)
    .bind(job_id)
    .execute(conn)
    .await?;
    Ok(())
}

/// Commit the handoff to Graph before releasing the message lock.
pub async fn start_request(
    conn: &mut PgConnection,
    account_id: Uuid,
    id: Uuid,
) -> sqlx::Result<()> {
    sqlx::query("UPDATE outbound_message SET request_started=true WHERE account_id=$1 AND id=$2")
        .bind(account_id)
        .bind(id)
        .execute(conn)
        .await?;
    Ok(())
}

/// Allow a rejected grant one sign-in before the message fails permanently.
pub async fn await_sign_in(
    conn: &mut PgConnection,
    account_id: Uuid,
    id: Uuid,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE outbound_message SET status=CASE WHEN error_reason IS NULL THEN 'pending' ELSE 'failed' END,
                request_started=false, sending_job_id=NULL, grant_rejected=true
        WHERE account_id=$1 AND id=$2",
    )
    .bind(account_id)
    .bind(id)
    .execute(conn)
    .await?;
    Ok(())
}

/// Put a throttled message back in line and remember how long it has waited.
pub async fn await_throttle(
    conn: &mut PgConnection,
    account_id: Uuid,
    id: Uuid,
    since: DateTime<Utc>,
    count: i32,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE outbound_message SET status=CASE WHEN error_reason IS NULL THEN 'pending' ELSE 'failed' END,
                request_started=false, sending_job_id=NULL,
                throttled_since=$3, throttle_count=$4
          WHERE account_id=$1 AND id=$2",
    )
    .bind(account_id)
    .bind(id)
    .bind(since)
    .bind(count)
    .execute(conn)
    .await?;
    Ok(())
}

/// Resolves a reservation still held by `job_id` after its attempt failed.
/// `None` releases it (nothing was sent and the job will retry); a reason
/// fails the message. Either way it never stays in `sending`.
pub async fn settle_send(
    conn: &mut PgConnection,
    account_id: Uuid,
    id: Uuid,
    job_id: i64,
    failure: Option<&str>,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE outbound_message
            SET status = CASE WHEN $4::text IS NULL AND error_reason IS NULL THEN 'pending' ELSE 'failed' END,
                request_started = false,
                sending_job_id = NULL,
                error_reason = coalesce($4, error_reason)
          WHERE account_id=$1 AND id=$2 AND status='sending' AND sending_job_id=$3",
    )
    .bind(account_id)
    .bind(id)
    .bind(job_id)
    .bind(failure)
    .execute(conn)
    .await?;
    Ok(())
}

/// Release only when safe to retry, atomically with retry scheduling.
pub async fn release_send(conn: &mut PgConnection, account_id: Uuid, id: Uuid) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE outbound_message SET status=CASE WHEN error_reason IS NULL THEN 'pending' ELSE 'failed' END,
                request_started=false, sending_job_id=NULL
                 WHERE account_id=$1 AND id=$2",
    )
    .bind(account_id)
    .bind(id)
    .execute(conn)
    .await?;
    Ok(())
}

/// The original run and its version, even after a later publish.
#[derive(FromRow)]
pub struct TapSource {
    pub automation_id: Uuid,
    pub flow: Value,
    pub status: String,
    pub current_node_id: Option<Uuid>,
    pub steps: i64,
    pub visits: Value,
}

/// Lock the automation against deactivation or deletion until the tap commits.
pub async fn tap_source(
    conn: &mut PgConnection,
    account_id: Uuid,
    contact_id: Uuid,
    run_id: Uuid,
    version: Uuid,
) -> sqlx::Result<Option<TapSource>> {
    sqlx::query_as(
        "SELECT r.automation_id, v.flow, r.status, r.current_node_id, r.visits,
                (SELECT count(*) FROM step_execution s
                  WHERE s.account_id = r.account_id AND s.run_id = r.id) AS steps
           FROM automation a
           JOIN run r ON r.account_id = a.account_id AND r.automation_id = a.id
           JOIN flow_version v ON v.account_id = r.account_id AND v.id = r.flow_version_id
                              AND v.automation_id = a.id
          WHERE a.account_id = $1 AND r.contact_id = $2 AND r.id = $3 AND v.id = $4
            AND a.status = 'active'
          FOR SHARE OF a FOR UPDATE OF r",
    )
    .bind(account_id)
    .bind(contact_id)
    .bind(run_id)
    .bind(version)
    .fetch_optional(conn)
    .await
}

pub struct Advance<'a> {
    pub status: &'a str,
    pub current_node_id: Option<Uuid>,
    pub ended: bool,
    pub visits: &'a Value,
    /// Why the run failed, when `status` is `failed`.
    pub error: Option<&'a str>,
}

/// Records where a resumed run stands after a step. Returns its new
/// `wait_seq`.
pub async fn advance(
    conn: &mut PgConnection,
    account_id: Uuid,
    run_id: Uuid,
    run: Advance<'_>,
    now: DateTime<Utc>,
) -> sqlx::Result<i32> {
    sqlx::query_scalar(
        "UPDATE run SET status = $3, current_node_id = $4, wait_seq = wait_seq + 1,
                        updated_at = $5, ended_at = CASE WHEN $6 THEN $5 END, visits = $7,
                        error = coalesce($8, error)
          WHERE account_id = $1 AND id = $2
         RETURNING wait_seq",
    )
    .bind(account_id)
    .bind(run_id)
    .bind(run.status)
    .bind(run.current_node_id)
    .bind(now)
    .bind(run.ended)
    .bind(run.visits)
    .bind(run.error)
    .fetch_one(conn)
    .await
}

/// A run stopped at a condition, as its lookup job needs it.
#[derive(Debug, Clone, FromRow)]
pub struct LookupRun {
    pub automation_id: Uuid,
    pub flow_version_id: Uuid,
    pub flow: Value,
    pub status: String,
    pub current_node_id: Option<Uuid>,
    pub wait_seq: i32,
    pub visits: Value,
    pub origin_comment_id: Option<String>,
    pub private_reply_used: bool,
    pub steps: i64,
}

/// The run of a lookup, if its automation is still active. With `lock`, the
/// run row is locked until the transaction ends.
pub async fn lookup_run(
    conn: &mut PgConnection,
    account_id: Uuid,
    run_id: Uuid,
    lock: bool,
) -> sqlx::Result<Option<LookupRun>> {
    let lock = if lock {
        "FOR SHARE OF a FOR UPDATE OF r"
    } else {
        ""
    };
    sqlx::query_as(&format!(
        "SELECT r.automation_id, r.flow_version_id, v.flow, r.status, r.current_node_id,
                r.wait_seq, r.visits, r.origin_comment_id, r.private_reply_used,
                (SELECT count(*) FROM step_execution s
                  WHERE s.account_id = r.account_id AND s.run_id = r.id) AS steps
           FROM run r
           JOIN automation a ON a.account_id = r.account_id AND a.id = r.automation_id
           JOIN flow_version v ON v.account_id = r.account_id AND v.id = r.flow_version_id
          WHERE r.account_id = $1 AND r.id = $2 AND a.status = 'active'
          {lock}"
    ))
    .bind(account_id)
    .bind(run_id)
    .fetch_optional(conn)
    .await
}
