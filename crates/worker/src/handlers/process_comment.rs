//! Routes one recorded comment and, when a trigger fires, starts a run.
//!
//! Runs under the contact's lock (ADR-0004). The run, its step log and its
//! outbound messages are committed in this job's transaction, and a send job
//! is queued for each message (ADR-0009). The run's first message is the
//! comment's private reply (ADR-0013).
//!
//! Routing safety (ADR-0003, ADR-0012): a paused contact or one over the
//! runs-per-hour guard starts nothing (the comment records why); a new run
//! cancels the contact's active run and withdraws the pending messages of
//! earlier runs (`superseded`) before it is inserted; a
//! run whose first steps exceed the steps guard is stopped
//! (`max_steps_per_run`) before any of its effects.

use anyhow::{Context, Result};
use chrono::Duration;
use dmchat_core::{
    messaging::{self, Delivery},
    route::{self, Decision, Event, Policy},
    trigger::{Comment, CommentTrigger, LiveTrigger, PostScope},
};
use dmchat_db::{
    automation::{self, CommentTriggerRow},
    contact,
    inbound::{self, CommentEvent},
    run::{self, NewOutbound, NewRun},
};
use dmchat_flow_engine::{ContactSnapshot, Effect, Flow, FlowOrigin, Input, RunState, step};
use dmchat_jobs::{Job, NewJob, kind};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use super::routing;
use crate::{Outcome, WorkerContext};

/// How long to wait before retrying when the contact's lock is taken.
const LOCK_RETRY: Duration = Duration::seconds(1);

pub async fn handle(ctx: &WorkerContext, conn: &mut PgConnection, job: &Job) -> Result<Outcome> {
    let account_id = job.account_id.context("process_comment needs an Account")?;
    let id: Uuid = job
        .payload
        .get("comment_event_id")
        .and_then(|v| v.as_str())
        .and_then(|v| v.parse().ok())
        .context("payload has no comment_event_id")?;
    if let Some(key) = &job.partition_key
        && !dmchat_jobs::try_lock_partition(conn, key).await?
    {
        return Ok(Outcome::Postpone(ctx.clock.now() + LOCK_RETRY));
    }
    let Some(comment) = inbound::find_comment_for_update(conn, account_id, id).await? else {
        return Ok(Outcome::Done);
    };
    if comment.status != "pending" {
        return Ok(Outcome::Done);
    }

    // One statement: every trigger comes with the version it was published
    // with, so a publish after this point cannot change what this run sends.
    let triggers = automation::live_comment_triggers(conn, account_id).await?;
    let versions: Vec<(Uuid, Uuid)> = triggers.iter().map(|t| (t.id, t.flow_version_id)).collect();
    let mut live: Vec<LiveTrigger> = triggers.into_iter().filter_map(live_trigger).collect();
    let event = Event::Comment(Comment {
        media_id: comment.media_id.clone(),
        text: comment.text.clone(),
        is_reply: comment.parent_id.is_some(),
    });
    let state =
        routing::contact_state(conn, account_id, comment.contact_id, ctx.clock.now()).await?;
    let decision = loop {
        let decision = route::route(&event, &state, &live);
        let Decision::StartRun { automation_id, .. } = &decision else {
            break decision;
        };
        // The automation may have been deactivated or deleted since its
        // triggers were read: then the comment goes to the remaining ones.
        if automation::lock_if_active(conn, account_id, *automation_id).await? {
            break decision;
        }
        let gone = *automation_id;
        live.retain(|t| t.automation_id != gone);
    };
    match decision {
        Decision::Record | Decision::PauseContact { .. } => {
            inbound::mark_comment(conn, account_id, id, "recorded", None).await?;
        }
        Decision::Hold(reason) => {
            tracing::info!(%account_id, contact_id = %comment.contact_id, reason = reason.as_str(), "comment held back");
            inbound::hold_comment(conn, account_id, id, reason.as_str()).await?;
        }
        Decision::StartRun {
            automation_id,
            trigger_id,
            supersedes: _,
        } => {
            let flow_version_id = versions
                .iter()
                .find(|(t, _)| *t == trigger_id)
                .map(|(_, v)| *v)
                .context("routed to an unknown trigger")?;
            let run_id = start_run(
                ctx,
                conn,
                account_id,
                automation_id,
                flow_version_id,
                &comment,
                &state.policy,
            )
            .await?;
            inbound::mark_comment(conn, account_id, id, "started_run", run_id).await?;
        }
    }
    Ok(Outcome::Done)
}

fn live_trigger(row: CommentTriggerRow) -> Option<LiveTrigger> {
    let post_scope = match (row.post_scope.as_str(), row.media_id) {
        ("any", _) => PostScope::Any,
        ("specific", Some(media_id)) => PostScope::Specific { media_id },
        _ => {
            tracing::error!(trigger_id = %row.id, "skipping a trigger with an unknown post scope");
            return None;
        }
    };
    Some(LiveTrigger {
        trigger_id: row.id,
        automation_id: row.automation_id,
        trigger: CommentTrigger {
            post_scope,
            keywords: row.keywords,
            exclude_keywords: row.exclude_keywords,
            include_replies: row.include_replies,
        },
    })
}

/// Starts a run of `flow_version_id`, the version the matching trigger was
/// published with, for the comment's contact.
async fn start_run(
    ctx: &WorkerContext,
    conn: &mut PgConnection,
    account_id: Uuid,
    automation_id: Uuid,
    flow_version_id: Uuid,
    comment: &CommentEvent,
    policy: &Policy,
) -> Result<Option<Uuid>> {
    let now = ctx.clock.now();
    let Some(flow) = automation::flow_version(conn, account_id, flow_version_id).await? else {
        return Ok(None);
    };
    // The newer run always wins (ADR-0003): free the contact's single active
    // run slot before inserting this one.
    if let Some(previous) =
        run::cancel_active(conn, account_id, comment.contact_id, "superseded", now).await?
    {
        tracing::debug!(%account_id, run_id = %previous, "run superseded");
    }
    // Messages of earlier runs still queued are withdrawn too: Release 0 runs
    // usually complete at once, while their sends wait in the outbox.
    run::withdraw_pending(conn, account_id, comment.contact_id, "superseded", true).await?;
    let identity = contact::identity(
        conn,
        account_id,
        comment.contact_id,
        comment.channel_account_id,
    )
    .await?
    .context("comment author has no identity")?;
    let snapshot = ContactSnapshot {
        username: identity.1,
    };
    let outcome = serde_json::from_value::<Flow>(flow)
        .context("stored flow version is not a valid flow")
        .and_then(|flow| {
            flow.validate(FlowOrigin::Comment)
                .map_err(|errors| anyhow::anyhow!("invalid comment flow: {errors:?}"))?;
            Ok(step(&flow, &RunState::new(), &snapshot, Input::Start)?)
        });
    let step = match outcome {
        Ok(step) => step,
        Err(error) => {
            tracing::error!(%automation_id, error = %format!("{error:#}"), "run failed to start");
            let run_id = run::insert(
                conn,
                account_id,
                NewRun {
                    automation_id,
                    flow_version_id,
                    contact_id: comment.contact_id,
                    status: "failed",
                    current_node_id: None,
                    origin_comment_id: Some(&comment.comment_id),
                    error: Some(&format!("{error:#}")),
                },
                true,
                now,
            )
            .await?;
            return Ok(Some(run_id));
        }
    };
    let run_id = run::insert(
        conn,
        account_id,
        NewRun {
            automation_id,
            flow_version_id,
            contact_id: comment.contact_id,
            status: step.state.status.as_str(),
            current_node_id: step.state.current_node,
            origin_comment_id: Some(&comment.comment_id),
            error: None,
        },
        !step.state.status.is_active(),
        now,
    )
    .await?;
    if !policy.allows_steps(0, step.executed.len()) {
        // Loop guard: log the steps allowed, then stop before any effect.
        let allowed = usize::try_from(policy.max_steps_per_run).unwrap_or(usize::MAX);
        for (node_id, node_type) in step.executed.iter().take(allowed) {
            run::log_step(conn, account_id, run_id, *node_id, node_type, now).await?;
        }
        run::stop(conn, account_id, run_id, "max_steps_per_run", now).await?;
        tracing::warn!(%account_id, %run_id, "run stopped by the steps-per-run guard");
        return Ok(Some(run_id));
    }
    for (node_id, node_type) in &step.executed {
        run::log_step(conn, account_id, run_id, *node_id, node_type, now).await?;
    }
    let mut private_reply_used = false;
    for (index, effect) in step.effects.iter().enumerate() {
        let (node, kind, comment_id, content) = match effect {
            Effect::LikeComment { node } => {
                (*node, "like", Some(comment.comment_id.as_str()), None)
            }
            Effect::PublicReply { node, variants } => {
                let text = (ctx.choose_reply)(variants).context("public reply has no variants")?;
                (
                    *node,
                    "public_reply",
                    // Keep public replies on the root of the thread.
                    Some(comment.parent_id.as_deref().unwrap_or(&comment.comment_id)),
                    Some(json!({"text": text})),
                )
            }
            Effect::SendMessage { node, message } => {
                let delivery =
                    messaging::next_delivery(Some(&comment.comment_id), private_reply_used);
                let (kind, comment_id) = match delivery {
                    Delivery::PrivateReply { .. } => {
                        private_reply_used = true;
                        run::use_private_reply(conn, account_id, run_id).await?;
                        ("private_reply", Some(comment.comment_id.as_str()))
                    }
                    Delivery::Direct => ("message", None),
                };
                (
                    *node,
                    kind,
                    comment_id,
                    Some(serde_json::to_value(message)?),
                )
            }
        };
        let key = format!("run:{run_id}:effect:{index}");
        let Some(outbound_id) = run::enqueue_outbound(
            conn,
            account_id,
            NewOutbound {
                channel_account_id: comment.channel_account_id,
                contact_id: comment.contact_id,
                run_id: Some(run_id),
                node_id: Some(node),
                kind,
                idempotency_key: &key,
                comment_id,
                content: content.as_ref(),
            },
            now,
        )
        .await?
        else {
            continue;
        };
        enqueue_send(
            conn,
            account_id,
            comment.channel_account_id,
            comment.contact_id,
            outbound_id,
            now,
        )
        .await?;
    }
    Ok(Some(run_id))
}

/// One contact on one Instagram account receives its effects in order, across
/// runs, throttling and pacing: a postponed or retried head send holds back
/// the later ones.
fn send_partition_key(channel_account_id: Uuid, contact_id: Uuid) -> String {
    format!("send:{channel_account_id}:{contact_id}")
}

async fn enqueue_send(
    conn: &mut PgConnection,
    account_id: Uuid,
    channel_account_id: Uuid,
    contact_id: Uuid,
    outbound_id: Uuid,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<()> {
    use sqlx::Connection;
    let mut tx = conn.begin().await?;
    dmchat_jobs::enqueue(
        &mut tx,
        NewJob::system(
            kind::SEND_OUTBOUND,
            json!({ "outbound_message_id": outbound_id }),
            now,
        )
        .account(account_id)
        .partition(send_partition_key(channel_account_id, contact_id)),
        now,
    )
    .await?;
    tx.commit().await?;
    Ok(())
}
