//! Route a tap in the version that issued its button. Ignore echoes of
//! DMChat's own sends. Any other echo is a human reply that cancels the active run
//! and pauses the contact (ADR-0012).
//!
//! A tap records what it did: the run it continued or started
//! (`continued_run`, `started_run`), or why it was held back (`recorded` with
//! `paused`, `max_runs_per_hour`, `inactive_automation` or
//! `invalid_payload`).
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

use super::{
    execution,
    lookup::{self, Driven, Subject},
    routing,
};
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
        let can_retry = job.attempts + 1 < job.max_attempts;
        let (status, run_id, hold) =
            match handle_tap(ctx, conn, account_id, &message, payload, can_retry).await? {
                Tap::Retry(reason) => return Ok(Outcome::Retry(reason)),
                Tap::Held(reason) => ("recorded", None, Some(reason)),
                Tap::Ran { run_id, resumed } => (
                    if resumed {
                        "continued_run"
                    } else {
                        "started_run"
                    },
                    Some(run_id),
                    None,
                ),
            };
        inbound::record_tap(conn, account_id, id, status, run_id, hold).await?;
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

/// What a tap did.
enum Tap {
    /// Held back, with the reason stored on the event.
    Held(&'static str),
    Ran {
        run_id: Uuid,
        resumed: bool,
    },
    /// A live lookup failed temporarily: retry the job.
    Retry(&'static str),
}

const INVALID_PAYLOAD: &str = "invalid_payload";

async fn handle_tap(
    ctx: &WorkerContext,
    conn: &mut sqlx::PgConnection,
    account_id: Uuid,
    message: &inbound::MessageEvent,
    payload: &str,
    can_retry: bool,
) -> Result<Tap> {
    use dmchat_flow_engine::{ContactSnapshot, Flow, FlowOrigin, Input, RunState, RunStatus};
    let Some(tap) = ctx.token_key.verify_tap(payload) else {
        tracing::warn!(%account_id, event_id = %message.id, "ignoring invalid tap signature");
        return Ok(Tap::Held(INVALID_PAYLOAD));
    };
    let now = ctx.clock.now();
    let contact_id = message.contact_id;
    let channel_account_id = message.channel_account_id;
    let flow_version_id = tap.flow_version_id;
    let Some(source) =
        run::tap_source(conn, account_id, contact_id, tap.run_id, flow_version_id).await?
    else {
        tracing::info!(%account_id, event_id = %message.id, "ignoring tap without an active automation and matching run version");
        return Ok(Tap::Held("inactive_automation"));
    };
    let state = routing::contact_state(conn, account_id, contact_id, now).await?;
    let decision = route::route(&Event::Tap { run_id: tap.run_id }, &state, &[]);
    let resume = match decision {
        Decision::ContinueTap { resume } => resume,
        Decision::Hold(reason) => {
            tracing::info!(%account_id, %contact_id, reason = reason.as_str(), "tap held back");
            return Ok(Tap::Held(reason.as_str()));
        }
        other => anyhow::bail!("unexpected decision for a tap: {other:?}"),
    };
    // A run started by a tap carries on the loop counts of the run that sent
    // the button (ADR-0002: the tap continues that flow).
    let visits = lookup::visits_from_json(source.visits);
    let run_state = if resume {
        RunState {
            status: RunStatus::parse(&source.status).context("unknown run status")?,
            current_node: source.current_node_id,
            visits,
        }
    } else {
        RunState {
            visits,
            ..RunState::new()
        }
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
        return Ok(Tap::Held(INVALID_PAYLOAD));
    }
    let input = Input::Tap {
        node: tap.node_id,
        button: tap.button_id,
    };
    let subject = Subject {
        account_id,
        contact_id,
        channel_account_id,
        can_retry,
    };
    let driven = lookup::drive(ctx, conn, &subject, &flow, &run_state, &snapshot, input).await?;
    let (step, failure) = match driven {
        Ok(Driven::Done { step, failure }) => (step, failure),
        Ok(Driven::Retry(reason)) => return Ok(Tap::Retry(reason)),
        Err(error) => {
            tracing::warn!(%account_id, %flow_version_id, %error, "cannot continue tap");
            return Ok(Tap::Held(INVALID_PAYLOAD));
        }
    };
    let status = step.state.status.as_str();
    let ended = !step.state.status.is_active();
    let current_node_id = step.state.current_node;
    let visits = lookup::visits_to_json(&step.state.visits);
    let (run_id, done) = if resume {
        run::advance(
            conn,
            account_id,
            tap.run_id,
            run::Advance {
                status,
                current_node_id,
                ended,
                visits: &visits,
                error: failure,
            },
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
                error: failure,
                visits: Some(&visits),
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
    .await?;
    Ok(Tap::Ran {
        run_id,
        resumed: resume,
    })
}
