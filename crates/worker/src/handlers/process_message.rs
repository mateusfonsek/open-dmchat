//! Route a tap in the version that issued its button. Ignore echoes of
//! DMChat's own sends. Any other echo is a human reply that cancels the active run
//! and pauses the contact (ADR-0012).
//!
//! Runs under the contact's lock (ADR-0004), so a contact's comments and
//! messages are handled one at a time, in arrival order.

use anyhow::{Context, Result};
use chrono::Duration;
use dmchat_core::route::{self, Decision, Event};
use dmchat_db::{
    contact, inbound,
    run::{self, EchoMatch},
};
use uuid::Uuid;

use super::{execution, routing};
use crate::{Outcome, WorkerContext};

/// How long to wait before retrying when the contact's lock is taken.
const LOCK_RETRY: Duration = Duration::seconds(1);

/// Meta may deliver the echo of one of our sends before the send job has
/// recorded its message id (or a send may be recorded without one). While
/// the contact has unsettled sends ([`run::classify_echo`]), an unmatched
/// echo is retried for up to this long before it counts as a human reply.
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
    if message.status != "pending" {
        return Ok(Outcome::Done);
    }
    let now = ctx.clock.now();
    if let Some(payload) = &message.tap_payload {
        handle_tap(ctx, conn, account_id, &message, payload).await?;
        inbound::mark_message(conn, account_id, id, "recorded").await?;
        return Ok(Outcome::Done);
    }
    let matched = run::classify_echo(
        conn,
        account_id,
        message.contact_id,
        &message.mid,
        message.received_at - ECHO_GRACE,
    )
    .await?;
    if matched == EchoMatch::Unsettled && now < message.received_at + ECHO_GRACE {
        return Ok(Outcome::Postpone(now + ECHO_RETRY));
    }
    let ours = matched == EchoMatch::Ours;
    let state = routing::contact_state(conn, account_id, message.contact_id, now).await?;
    match route::route(&Event::Echo { ours }, &state, &[]) {
        Decision::PauseContact { until, cancel_run } => {
            if cancel_run.is_some() {
                run::cancel_active(conn, account_id, message.contact_id, "human_reply", now)
                    .await?;
            }
            // The owner is talking: nothing queued for the contact goes out.
            let withdrawn =
                run::withdraw_pending(conn, account_id, message.contact_id, "human_reply", false)
                    .await?;
            contact::pause(conn, account_id, message.contact_id, until).await?;
            tracing::info!(%account_id, contact_id = %message.contact_id, %until, withdrawn, "human reply: contact paused");
            inbound::mark_message(conn, account_id, id, "human_reply").await?;
        }
        _ => {
            inbound::mark_message(conn, account_id, id, "recorded").await?;
        }
    }
    Ok(Outcome::Done)
}

async fn handle_tap(
    ctx: &WorkerContext,
    conn: &mut sqlx::PgConnection,
    account_id: Uuid,
    message: &inbound::MessageEvent,
    payload: &str,
) -> Result<()> {
    use dmchat_flow_engine::{ContactSnapshot, Flow, FlowOrigin, Input, RunState, RunStatus, step};
    let Some(tap) = ctx.token_key.verify_tap(payload) else {
        tracing::warn!(%account_id, event_id = %message.id, "ignoring invalid tap signature");
        return Ok(());
    };
    let now = ctx.clock.now();
    let contact_id = message.contact_id;
    let channel_account_id = message.channel_account_id;
    let flow_version_id = tap.flow_version_id;
    let Some(source) =
        run::tap_source(conn, account_id, contact_id, tap.run_id, flow_version_id).await?
    else {
        tracing::info!(%account_id, event_id = %message.id, "ignoring tap without an active automation and matching run version");
        return Ok(());
    };
    let state = routing::contact_state(conn, account_id, contact_id, now).await?;
    let decision = route::route(&Event::Tap { run_id: tap.run_id }, &state, &[]);
    let Decision::ContinueTap { resume } = decision else {
        tracing::info!(%account_id, %contact_id, ?decision, "tap held back");
        return Ok(());
    };
    let run_state = if resume {
        RunState {
            status: RunStatus::parse(&source.status).context("unknown run status")?,
            current_node: source.current_node_id,
        }
    } else {
        RunState::new()
    };
    let snapshot = ContactSnapshot {
        username: contact::identity(conn, account_id, contact_id, channel_account_id)
            .await?
            .context("tap has no identity")?
            .1,
    };
    let flow: Flow = serde_json::from_value(source.flow)?;
    if let Err(errors) = flow.validate(FlowOrigin::Comment) {
        tracing::warn!(%account_id, %flow_version_id, ?errors, "invalid tap flow");
        return Ok(());
    }
    let input = Input::Tap {
        node: tap.node_id,
        button: tap.button_id,
    };
    let step = match step(&flow, &run_state, &snapshot, input) {
        Ok(step) => step,
        Err(error) => {
            tracing::warn!(%account_id, %flow_version_id, %error, "cannot continue tap");
            return Ok(());
        }
    };
    let status = step.state.status.as_str();
    let ended = !step.state.status.is_active();
    let current_node_id = step.state.current_node;
    let (run_id, done) = if resume {
        run::advance(
            conn,
            account_id,
            tap.run_id,
            status,
            current_node_id,
            ended,
            now,
        )
        .await?;
        (tap.run_id, u32::try_from(source.steps).unwrap_or(u32::MAX))
    } else {
        execution::supersede(conn, account_id, contact_id, now).await?;
        let id = run::insert(
            conn,
            account_id,
            run::NewRun {
                automation_id: source.automation_id,
                flow_version_id,
                contact_id,
                status,
                current_node_id,
                origin_comment_id: None,
                error: None,
            },
            ended,
            now,
        )
        .await?;
        (id, 0)
    };
    execution::apply(
        ctx,
        conn,
        execution::Execution {
            account_id,
            contact_id,
            channel_account_id,
            flow_version_id,
            run_id,
            comment: None,
            done,
        },
        &state.policy,
        step,
    )
    .await
}
