//! Routes one recorded messaging event. Release 0 handles echoes: a message
//! the Instagram account sent. An echo of one of DMChat's sends does nothing;
//! any other echo is a human reply, which cancels the contact's active run
//! and pauses the contact (ADR-0012).
//!
//! Runs under the contact's lock (ADR-0004), so a contact's comments and
//! messages are handled one at a time, in arrival order.

use anyhow::{Context, Result};
use chrono::Duration;
use dmchat_core::route::{self, Decision, Event};
use dmchat_db::{contact, inbound, run};
use uuid::Uuid;

use super::routing;
use crate::{Outcome, WorkerContext};

/// How long to wait before retrying when the contact's lock is taken.
const LOCK_RETRY: Duration = Duration::seconds(1);

/// Meta may deliver the echo of one of our sends before the send job has
/// recorded its message id. While the contact has unsettled sends, an
/// unmatched echo is retried for up to this long before it counts as a
/// human reply.
pub const ECHO_GRACE: Duration = Duration::seconds(30);
const ECHO_RETRY: Duration = Duration::seconds(2);

pub async fn handle(
    ctx: &WorkerContext,
    conn: &mut sqlx::PgConnection,
    job: &dmchat_jobs::Job,
) -> Result<Outcome> {
    let account_id = job.account_id.context("process_message needs an Account")?;
    let id: Uuid = job
        .payload
        .get("message_event_id")
        .and_then(|v| v.as_str())
        .and_then(|v| v.parse().ok())
        .context("payload has no message_event_id")?;
    if let Some(key) = &job.partition_key
        && !dmchat_jobs::try_lock_partition(conn, key).await?
    {
        return Ok(Outcome::Postpone(ctx.clock.now() + LOCK_RETRY));
    }
    let Some(message) = inbound::find_message_for_update(conn, account_id, id).await? else {
        return Ok(Outcome::Done);
    };
    if message.status != "pending" || message.kind != "echo" {
        return Ok(Outcome::Done);
    }
    let now = ctx.clock.now();
    let ours = run::is_our_send(conn, account_id, &message.mid).await?;
    if !ours
        && now < message.received_at + ECHO_GRACE
        && run::has_unsettled_outbound(conn, account_id, message.contact_id).await?
    {
        return Ok(Outcome::Postpone(now + ECHO_RETRY));
    }
    let state = routing::contact_state(conn, account_id, message.contact_id, now).await?;
    match route::route(&Event::Echo { ours }, &state, &[]) {
        Decision::PauseContact { until, cancel_run } => {
            if cancel_run.is_some() {
                run::cancel_active(conn, account_id, message.contact_id, "human_reply", now)
                    .await?;
            }
            contact::pause(conn, account_id, message.contact_id, until).await?;
            tracing::info!(%account_id, contact_id = %message.contact_id, %until, "human reply: contact paused");
            inbound::mark_message(conn, account_id, id, "human_reply").await?;
        }
        _ => {
            inbound::mark_message(conn, account_id, id, "recorded").await?;
        }
    }
    Ok(Outcome::Done)
}
