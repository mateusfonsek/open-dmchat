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
    route::{self, Decision, Event, Policy},
    trigger::{Comment, CommentTrigger, LiveTrigger, PostScope},
};
use dmchat_db::{
    automation::{self, CommentTriggerRow},
    contact,
    inbound::{self, CommentEvent},
    run::{self, NewRun},
};
use dmchat_flow_engine::{ContactSnapshot, Flow, FlowOrigin, Input, RunState};
use dmchat_jobs::Job;
use sqlx::PgConnection;
use uuid::Uuid;

use super::{
    execution,
    lookup::{self, Driven, Subject},
    routing,
};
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
        Decision::ContinueTap { .. } | Decision::Record | Decision::PauseContact { .. } => {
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
            let started = start_run(
                ctx,
                conn,
                Start {
                    account_id,
                    automation_id,
                    flow_version_id,
                    comment: &comment,
                    policy: &state.policy,
                    can_retry: job.attempts + 1 < job.max_attempts,
                },
            )
            .await?;
            let run_id = match started {
                Started::Run(run_id) => run_id,
                Started::Retry(reason) => return Ok(Outcome::Retry(reason)),
            };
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

struct Start<'a> {
    account_id: Uuid,
    automation_id: Uuid,
    flow_version_id: Uuid,
    comment: &'a CommentEvent,
    policy: &'a Policy,
    can_retry: bool,
}

enum Started {
    /// The run, or `None` when its flow version is gone.
    Run(Option<Uuid>),
    /// A live lookup failed temporarily: retry the job. Nothing was written.
    Retry(&'static str),
}

/// Starts a run of `flow_version_id`, the version the matching trigger was
/// published with, for the comment's contact.
async fn start_run(
    ctx: &WorkerContext,
    conn: &mut PgConnection,
    start: Start<'_>,
) -> Result<Started> {
    let Start {
        account_id,
        automation_id,
        flow_version_id,
        comment,
        policy,
        can_retry,
    } = start;
    let now = ctx.clock.now();
    let Some(flow) = automation::flow_version(conn, account_id, flow_version_id).await? else {
        return Ok(Started::Run(None));
    };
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
    let flow = serde_json::from_value::<Flow>(flow)
        .context("stored flow version is not a valid flow")
        .and_then(|flow| {
            flow.validate(FlowOrigin::Comment)
                .map_err(|errors| anyhow::anyhow!("invalid comment flow: {errors:?}"))?;
            Ok(flow)
        });
    let outcome = match flow {
        Ok(flow) => {
            let subject = Subject {
                account_id,
                contact_id: comment.contact_id,
                channel_account_id: comment.channel_account_id,
                can_retry,
            };
            match lookup::drive(
                ctx,
                conn,
                &subject,
                &flow,
                &RunState::new(),
                &snapshot,
                Input::Start,
            )
            .await?
            {
                Ok(Driven::Retry(reason)) => return Ok(Started::Retry(reason)),
                Ok(Driven::Done { step, failure }) => Ok((step, failure)),
                Err(error) => Err(anyhow::Error::from(error)),
            }
        }
        Err(error) => Err(error),
    };
    // The newer run always wins (ADR-0003).
    execution::supersede(conn, account_id, comment.contact_id, now).await?;
    let (step, failure) = match outcome {
        Ok(outcome) => outcome,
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
                    visits: None,
                },
                true,
                now,
            )
            .await?;
            return Ok(Started::Run(Some(run_id)));
        }
    };
    let visits = lookup::visits_to_json(&step.state.visits);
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
            error: failure,
            visits: Some(&visits),
        },
        !step.state.status.is_active(),
        now,
    )
    .await?;
    execution::apply(
        ctx,
        conn,
        execution::Execution {
            account_id,
            run_id,
            flow_version_id,
            contact_id: comment.contact_id,
            channel_account_id: comment.channel_account_id,
            comment: Some(comment),
            done: 0,
        },
        policy,
        step,
    )
    .await?;
    Ok(Started::Run(Some(run_id)))
}
