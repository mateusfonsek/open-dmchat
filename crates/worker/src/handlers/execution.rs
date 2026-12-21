//! Commit steps and effects for both comment and tap entry points.
use crate::WorkerContext;
use anyhow::{Context, Result};
use dmchat_core::{
    messaging::{self, Delivery},
    route::Policy,
};
use dmchat_db::{
    inbound::CommentEvent,
    run::{self, NewOutbound},
    token::Tap,
};
use dmchat_flow_engine::{Effect, Step};
use dmchat_jobs::{NewJob, kind};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

pub(super) async fn supersede(
    conn: &mut PgConnection,
    account_id: Uuid,
    contact_id: Uuid,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<()> {
    // The newer run always wins (ADR-0003): free the contact's single active
    // run slot before inserting this one.
    if let Some(previous) =
        run::cancel_active(conn, account_id, contact_id, "superseded", now).await?
    {
        tracing::debug!(%account_id, run_id = %previous, "run superseded");
    }
    // Messages of earlier runs still queued are withdrawn too: Release 0 runs
    // usually complete at once, while their sends wait in the outbox.
    run::withdraw_pending(conn, account_id, contact_id, "superseded", true).await?;

    Ok(())
}

pub(super) struct Execution<'a> {
    pub account_id: Uuid,
    pub run_id: Uuid,
    pub flow_version_id: Uuid,
    pub channel_account_id: Uuid,
    pub contact_id: Uuid,
    pub comment: Option<&'a CommentEvent>,
    pub done: u32,
    /// The run's `wait_seq` as just stored: a lookup job carries it, so its
    /// result is dropped once the run moved on.
    pub wait_seq: i32,
}

pub(super) async fn apply(
    ctx: &WorkerContext,
    conn: &mut PgConnection,
    run: Execution<'_>,
    policy: &Policy,
    step: Step,
) -> Result<()> {
    let Execution {
        account_id,
        run_id,
        flow_version_id,
        channel_account_id,
        contact_id,
        comment,
        done,
        wait_seq,
    } = run;
    let now = ctx.clock.now();
    if !policy.allows_steps(done, step.executed.len()) {
        // Loop guard: log the steps allowed, then stop before any effect.
        let allowed =
            usize::try_from(policy.max_steps_per_run.saturating_sub(done)).unwrap_or(usize::MAX);
        for (node_id, node_type) in step.executed.iter().take(allowed) {
            run::log_step(conn, account_id, run_id, *node_id, node_type, now).await?;
        }
        run::stop(conn, account_id, run_id, "max_steps_per_run", now).await?;
        tracing::warn!(%account_id, %run_id, "run stopped by the steps-per-run guard");
        return Ok(());
    }
    for (node_id, node_type) in &step.executed {
        run::log_step(conn, account_id, run_id, *node_id, node_type, now).await?;
    }
    let mut private_reply_used = false;
    for (index, effect) in step.effects.iter().enumerate() {
        let (node, kind, comment_id, content) = match effect {
            // Always the last effect: the run is stored `running` at the
            // condition and a lookup job resumes it (ADR-0004: Meta is never
            // called under the contact's lock).
            Effect::LookUp { node, .. } => {
                use sqlx::Connection;
                let mut tx = conn.begin().await?;
                dmchat_jobs::enqueue(
                    &mut tx,
                    NewJob::system(
                        kind::RUN_LOOKUP,
                        json!({
                            "run_id": run_id,
                            "node_id": node,
                            "wait_seq": wait_seq,
                            "contact_id": contact_id,
                            "channel_account_id": channel_account_id,
                        }),
                        now,
                    )
                    .account(account_id)
                    .partition(dmchat_jobs::contact_partition_key(account_id, contact_id)),
                    now,
                )
                .await?;
                tx.commit().await?;
                continue;
            }
            Effect::LikeComment { node } => (
                *node,
                "like",
                Some(comment.context("like without comment")?.comment_id.as_str()),
                None,
            ),
            Effect::PublicReply { node, variants } => {
                let comment = comment.context("public reply without comment")?;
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
                let delivery = messaging::next_delivery(
                    comment.map(|c| c.comment_id.as_str()),
                    private_reply_used,
                );
                let (kind, comment_id) = match delivery {
                    Delivery::PrivateReply { .. } => {
                        private_reply_used = true;
                        run::use_private_reply(conn, account_id, run_id).await?;
                        ("private_reply", comment.map(|c| c.comment_id.as_str()))
                    }
                    Delivery::Direct => ("message", None),
                };
                (
                    *node,
                    kind,
                    comment_id,
                    Some(serde_json::to_value(message.message(|button_id| {
                        ctx.token_key.sign_tap(Tap {
                            run_id,
                            flow_version_id,
                            node_id: *node,
                            button_id,
                        })
                    }))?),
                )
            }
        };
        let index = index + done as usize;
        let key = format!("run:{run_id}:effect:{index}");
        let Some(outbound_id) = run::enqueue_outbound(
            conn,
            account_id,
            NewOutbound {
                channel_account_id,
                contact_id,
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
            channel_account_id,
            contact_id,
            outbound_id,
            now,
        )
        .await?;
    }
    Ok(())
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

/// Visit counts as stored in `run.visits`.
pub(super) fn visits_to_json(visits: &std::collections::BTreeMap<Uuid, u32>) -> serde_json::Value {
    serde_json::to_value(visits).unwrap_or_default()
}

pub(super) fn visits_from_json(value: serde_json::Value) -> std::collections::BTreeMap<Uuid, u32> {
    serde_json::from_value(value).unwrap_or_default()
}
