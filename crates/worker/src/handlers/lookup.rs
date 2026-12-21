//! Drives `step` through conditions: when a step stops with
//! [`Effect::LookUp`], the facts are looked up live through the Graph seam
//! (never cached) and the condition is resumed with them, in the same job.
//!
//! The follow status comes from the User Profile API. Instagram's consent
//! error (code 230) means "unknown" (ADR-0007). Other errors follow the
//! delivery error mapping: throttling and temporary failures retry the job
//! (nothing has been written yet), a token error breaks the Business
//! connection, and anything else fails the run at the condition with a reason.

use std::collections::BTreeMap;

use anyhow::Result;
use dmchat_channel_instagram::{
    graph::GraphError,
    profile,
    send::{self, Rejection},
};
use dmchat_db::{account, contact};
use dmchat_flow_engine::{
    ContactSnapshot, Effect, Fact, Facts, Flow, FollowStatus, Input, NodeId, RunState, RunStatus,
    Step, StepError, engine::MAX_STEPS_PER_CALL, step,
};
use serde_json::Value;
use sqlx::{Connection, PgConnection};
use uuid::Uuid;

use crate::WorkerContext;

/// Who the run is for: where its facts are looked up.
pub(super) struct Subject {
    pub account_id: Uuid,
    pub contact_id: Uuid,
    pub channel_account_id: Uuid,
    /// The job has attempts left: a temporary lookup failure retries it
    /// instead of failing the run.
    pub can_retry: bool,
}

pub(super) enum Driven {
    /// Every step `step` could take, merged across lookups. With `failure`,
    /// a lookup failed for good and the run is `failed` at its condition.
    Done {
        step: Step,
        failure: Option<&'static str>,
    },
    /// A lookup failed temporarily: retry the job. Nothing was written.
    Retry(&'static str),
}

/// Runs `step` from `input`, resolving every lookup it asks for.
pub(super) async fn drive(
    ctx: &WorkerContext,
    conn: &mut PgConnection,
    subject: &Subject,
    flow: &Flow,
    state: &RunState,
    snapshot: &ContactSnapshot,
    input: Input,
) -> Result<Result<Driven, StepError>> {
    let mut out = match step(flow, state, snapshot, input) {
        Ok(out) => out,
        Err(error) => return Ok(Err(error)),
    };
    let mut effects = Vec::new();
    let mut executed = Vec::new();
    loop {
        executed.append(&mut out.executed);
        // A flow that keeps looking facts up without sending is a bug: do
        // not let it call Instagram forever.
        if executed.len() > MAX_STEPS_PER_CALL {
            return Ok(Err(StepError::TooManySteps));
        }
        let lookup = match out.effects.last() {
            Some(Effect::LookUp { node, facts }) => Some((*node, facts.clone())),
            _ => None,
        };
        if lookup.is_some() {
            out.effects.pop();
        }
        effects.append(&mut out.effects);
        let Some((node, wanted)) = lookup else {
            return Ok(Ok(Driven::Done {
                step: Step {
                    state: out.state,
                    effects,
                    executed,
                },
                failure: None,
            }));
        };
        let mut facts = Facts::default();
        for fact in wanted {
            match fact {
                Fact::FollowStatus => match follow_status(ctx, conn, subject).await? {
                    Ok(status) => facts.follow_status = Some(status),
                    Err(Failure::Retry(reason)) if subject.can_retry => {
                        return Ok(Ok(Driven::Retry(reason)));
                    }
                    Err(Failure::Retry(reason) | Failure::Fail(reason)) => {
                        tracing::warn!(account_id = %subject.account_id, %node, reason, "follow status lookup failed");
                        return Ok(Ok(Driven::Done {
                            step: Step {
                                state: RunState {
                                    status: RunStatus::Failed,
                                    ..out.state
                                },
                                effects,
                                executed,
                            },
                            failure: Some(reason),
                        }));
                    }
                },
            }
        }
        out = match step(flow, &out.state, snapshot, Input::Facts { node, facts }) {
            Ok(out) => out,
            Err(error) => return Ok(Err(error)),
        };
    }
}

enum Failure {
    Retry(&'static str),
    Fail(&'static str),
}

/// The Business connection's token was refused (or already was).
const ACCESS_LOST: &str = "Instagram access lost: sign in again";

/// Asks Instagram, now, whether the contact follows the account.
async fn follow_status(
    ctx: &WorkerContext,
    conn: &mut PgConnection,
    subject: &Subject,
) -> Result<Result<FollowStatus, Failure>> {
    let account_id = subject.account_id;
    // The channel account stays locked through the call, as for sends: the
    // token belongs to the Business connection that holds it now.
    let mut grant = conn.begin().await?;
    let Some(credentials) = account::credentials(&mut grant, account_id).await? else {
        return Ok(Err(Failure::Fail("Account has no channel account")));
    };
    if credentials.channel_account_id != subject.channel_account_id {
        return Ok(Err(Failure::Fail("channel account changed")));
    }
    if credentials.disconnected {
        return Ok(Err(if credentials.broken {
            Failure::Fail(ACCESS_LOST)
        } else {
            Failure::Fail("account disconnected")
        }));
    }
    let Ok(token) = ctx
        .token_key
        .decrypt(&credentials.business, &credentials.encrypted_token)
    else {
        return Ok(Err(Failure::Fail(
            "cannot decrypt the Business connection token",
        )));
    };
    let Some((igsid, _)) = contact::identity(
        &mut grant,
        account_id,
        subject.contact_id,
        subject.channel_account_id,
    )
    .await?
    else {
        return Ok(Err(Failure::Fail(
            "contact has no identity on this channel account",
        )));
    };
    let answer = profile::follows_account(ctx.graph.as_ref(), &token, &igsid).await;
    // Release the channel lock before updating the Business connection.
    grant.rollback().await?;
    Ok(match answer {
        Ok(Some(true)) => Ok(FollowStatus::Yes),
        Ok(Some(false)) => Ok(FollowStatus::No),
        Ok(None) => Ok(FollowStatus::Unknown),
        Err(GraphError::NotSent | GraphError::Transport(_)) => {
            Err(Failure::Retry("could not reach Instagram"))
        }
        Err(GraphError::Api {
            http_status,
            code,
            subcode,
            ..
        }) => match send::rejection(http_status, code, subcode) {
            Rejection::Throttled => Err(Failure::Retry("Instagram rate limit reached")),
            Rejection::Temporary => Err(Failure::Retry("Instagram temporarily unavailable")),
            Rejection::BrokenConnection => {
                account::break_connection(conn, account_id, &credentials).await?;
                Err(Failure::Fail(ACCESS_LOST))
            }
            Rejection::Permanent(reason) => Err(Failure::Fail(reason)),
        },
    })
}

/// Visit counts as stored in `run.visits`.
pub(super) fn visits_to_json(visits: &BTreeMap<NodeId, u32>) -> Value {
    serde_json::to_value(visits).unwrap_or_default()
}

pub(super) fn visits_from_json(value: Value) -> BTreeMap<NodeId, u32> {
    serde_json::from_value(value).unwrap_or_default()
}
