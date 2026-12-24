//! Looks up the facts a run's condition reads (Release 0: the contact's
//! follow status) and resumes the run with them.
//!
//! A step that reaches a condition stores the run `running` at it and queues
//! this job on the contact's partition, so the contact's later events wait
//! behind it. Meta is never called while a transaction or lock is held
//! (ADR-0004):
//!
//! 1. [`reserve`] checks the run and reserves a Graph slot. After commit,
//!    [`prepare`] loads the grant and rechecks account and app pauses;
//! 2. [`call`]: `GET /<IGSID>?fields=is_user_follow_business`, live, never
//!    cached, with nothing locked;
//! 3. [`complete`], in a new short transaction: drops the answer and asks
//!    again if a sign-in replaced the grant the call used (same channel
//!    account, business and token ciphertext, which every sign-in rewrites);
//!    otherwise records a throttle as a cooldown, takes the contact's lock,
//!    and resumes the run only if its automation is active and its
//!    `wait_seq` still matches; a stale result is dropped.
//!
//! Code 230 (no consent yet) means "unknown" (ADR-0007). Throttling and
//! temporary failures retry the job, then fail the run; a token error breaks
//! the Business connection and fails the run; other errors fail the run with
//! the mapped reason.

use anyhow::{Context, Result};
use dmchat_channel_instagram::{
    graph::GraphError,
    profile,
    send::{self, Rejection},
};
use dmchat_db::{
    account::{self, SendSlot},
    contact, inbound, run,
};
use dmchat_flow_engine::{
    ContactSnapshot, Facts, Flow, FollowStatus, Input, RunState, RunStatus, step,
};
use dmchat_jobs::Job;
use serde::Deserialize;
use sqlx::PgConnection;
use uuid::Uuid;

use super::{Prepared, execution, routing, send_outbound::cool_down};
use crate::{Outcome, WorkerContext};

/// The Business connection's token was refused (or already was).
const ACCESS_LOST: &str = "Instagram access lost: sign in again";

#[derive(Debug, Clone, Copy, Deserialize)]
pub struct Payload {
    run_id: Uuid,
    node_id: Uuid,
    wait_seq: i32,
    contact_id: Uuid,
    channel_account_id: Uuid,
}

/// A lookup ready to be made, outside any transaction.
pub struct Call {
    credentials: account::Credentials,
    token: String,
    igsid: String,
}

/// What Instagram answered, as far as the run is concerned.
enum Answer {
    Facts(FollowStatus),
    Retry(&'static str),
    Fail(&'static str),
}

fn payload(job: &Job) -> Result<(Uuid, Payload)> {
    let account_id = job.account_id.context("run_lookup needs an Account")?;
    let payload =
        serde_json::from_value(job.payload.clone()).context("run_lookup payload is invalid")?;
    Ok((account_id, payload))
}

/// Whether the run still waits at this lookup's condition.
fn waits(run: &run::LookupRun, payload: &Payload) -> bool {
    run.status == RunStatus::Running.as_str()
        && run.current_node_id == Some(payload.node_id)
        && run.wait_seq == payload.wait_seq
}

/// Reserve only for a run still waiting at this condition.
pub async fn reserve(
    ctx: &WorkerContext,
    conn: &mut PgConnection,
    job: &Job,
) -> Result<Option<Outcome>> {
    let (account_id, payload) = payload(job)?;
    let fail = |reason| Answer::Fail(reason);
    match run::lookup_run(conn, account_id, payload.run_id, false).await? {
        Some(run) if waits(&run, &payload) => {}
        _ => return Ok(Some(Outcome::Done)),
    }
    // A lookup is a Graph call like a send: it waits out the same pacing and
    // cooldowns (#10's limiter) and takes a slot.
    dmchat_jobs::lock_claim(conn, job).await?;
    match account::reserve_send_slot(
        conn,
        account_id,
        ctx.clock.now(),
        ctx.send_interval,
        ctx.send_burst,
    )
    .await?
    {
        SendSlot::Reserved => Ok(None),
        SendSlot::Wait(at) => Ok(Some(Outcome::Postpone(at))),
        SendSlot::Missing => {
            let reason = "Account has no channel account";
            Ok(Some(finish(ctx, conn, job, fail(reason)).await?))
        }
    }
}

/// Load the current grant and recheck both pauses after reserving.
pub async fn prepare(ctx: &WorkerContext, conn: &mut PgConnection, job: &Job) -> Result<Prepared> {
    let (account_id, payload) = payload(job)?;
    let fail = |reason| Answer::Fail(reason);
    dmchat_jobs::lock_claim(conn, job).await?;
    let Some(credentials) = account::credentials(conn, account_id).await? else {
        let outcome = finish(ctx, conn, job, fail("Account has no channel account")).await?;
        return Ok(Prepared::Done(outcome));
    };
    let unusable = if credentials.channel_account_id != payload.channel_account_id {
        Some("channel account changed")
    } else if credentials.broken {
        Some(ACCESS_LOST)
    } else if credentials.disconnected {
        Some("account disconnected")
    } else {
        None
    };
    if let Some(reason) = unusable {
        return Ok(Prepared::Done(finish(ctx, conn, job, fail(reason)).await?));
    }
    let Ok(token) = ctx
        .token_key
        .decrypt(&credentials.business, &credentials.encrypted_token)
    else {
        let reason = "cannot decrypt the Business connection token";
        return Ok(Prepared::Done(finish(ctx, conn, job, fail(reason)).await?));
    };
    let Some((igsid, _)) = contact::identity(
        conn,
        account_id,
        payload.contact_id,
        payload.channel_account_id,
    )
    .await?
    else {
        let reason = "contact has no identity on this channel account";
        return Ok(Prepared::Done(finish(ctx, conn, job, fail(reason)).await?));
    };
    if let Some(at) = account::send_pause(conn, account_id, ctx.clock.now()).await? {
        return Ok(Prepared::Done(Outcome::Postpone(at)));
    }
    Ok(Prepared::Lookup(Box::new(Call {
        credentials,
        token,
        igsid,
    })))
}

/// Step 2. No transaction is open.
pub async fn call(ctx: &WorkerContext, call: &Call) -> Result<Option<bool>, GraphError> {
    profile::follows_account(ctx.graph.as_ref(), &call.token, &call.igsid).await
}

/// Step 3. Runs in a new transaction, committed with the job's state change.
pub async fn complete(
    ctx: &WorkerContext,
    conn: &mut PgConnection,
    job: &Job,
    call: Call,
    answer: Result<Option<bool>, GraphError>,
) -> Result<Outcome> {
    let (account_id, payload) = payload(job)?;
    dmchat_jobs::lock_claim(conn, job).await?;
    // A refused token invalidates only the grant the call used (guarded by
    // its ciphertext). Done before the channel account is locked below:
    // sign-in takes the Business connection, then the channel account.
    let rejection = match &answer {
        Err(GraphError::Api {
            http_status,
            code,
            subcode,
            ..
        }) => Some(send::rejection(*http_status, *code, *subcode)),
        _ => None,
    };
    if rejection == Some(Rejection::BrokenConnection) {
        account::break_connection(conn, account_id, &call.credentials).await?;
    }
    // The answer only counts if the grant that asked is still the Instagram
    // account's (ADR-0001): after a sign-in replaced it, an old "yes" or an
    // old token error says nothing about the new grant. Ask again with it.
    // `credentials` keeps the channel account locked until commit, so a
    // sign-in cannot replace the grant before the answer is applied.
    let current = if rejection == Some(Rejection::Throttled) {
        account::credentials_for_cooldown(conn, account_id).await?
    } else {
        account::credentials(conn, account_id).await?
    };
    if !current.is_some_and(|c| same_grant(&c, &call.credentials)) {
        tracing::info!(%account_id, run_id = %payload.run_id, "grant replaced during the lookup: asking again");
        return Ok(Outcome::Postpone(ctx.clock.now()));
    }
    let answer = match answer {
        Ok(Some(true)) => Answer::Facts(FollowStatus::Yes),
        Ok(Some(false)) => Answer::Facts(FollowStatus::No),
        Ok(None) => Answer::Facts(FollowStatus::Unknown),
        Err(GraphError::NotSent | GraphError::Transport(_)) => {
            Answer::Retry("could not reach Instagram")
        }
        Err(GraphError::Api {
            http_status,
            code,
            subcode,
            usage,
            ..
        }) => match send::rejection(http_status, code, subcode) {
            Rejection::Throttled => {
                let resume_at = cool_down(
                    conn,
                    account_id,
                    code,
                    usage,
                    job.attempts + 1,
                    ctx.clock.now(),
                )
                .await?;
                let reason = "Instagram rate limit reached";
                if job.attempts + 1 < job.max_attempts {
                    return Ok(Outcome::RetryAt(reason, resume_at));
                }
                Answer::Fail(reason)
            }
            Rejection::Temporary => Answer::Retry("Instagram temporarily unavailable"),
            Rejection::BrokenConnection => Answer::Fail(ACCESS_LOST),
            Rejection::Permanent(reason) => Answer::Fail(reason),
        },
    };
    let answer = match answer {
        Answer::Retry(reason) if job.attempts + 1 < job.max_attempts => {
            return Ok(Outcome::Retry(reason));
        }
        Answer::Retry(reason) => Answer::Fail(reason),
        other => other,
    };
    finish(ctx, conn, job, answer).await
}

/// Whether two credentials are the same grant of the same channel account.
fn same_grant(a: &account::Credentials, b: &account::Credentials) -> bool {
    a.channel_account_id == b.channel_account_id
        && a.business == b.business
        && a.encrypted_token == b.encrypted_token
}

/// Resumes or fails the run under the contact's lock, if it still waits on
/// this lookup.
async fn finish(
    ctx: &WorkerContext,
    conn: &mut PgConnection,
    job: &Job,
    answer: Answer,
) -> Result<Outcome> {
    let (account_id, payload) = payload(job)?;
    if let Some(key) = &job.partition_key {
        dmchat_jobs::lock_partition(conn, key).await?;
    }
    let Some(source) = run::lookup_run(conn, account_id, payload.run_id, true).await? else {
        return Ok(Outcome::Done);
    };
    if !waits(&source, &payload) {
        tracing::debug!(%account_id, run_id = %payload.run_id, "dropping a stale lookup");
        return Ok(Outcome::Done);
    }
    let now = ctx.clock.now();
    let fail = Failed {
        account_id,
        payload,
        visits: source.visits.clone(),
        now,
    };
    let status = match answer {
        Answer::Facts(status) => status,
        Answer::Retry(reason) | Answer::Fail(reason) => {
            fail.record(conn, reason).await?;
            return Ok(Outcome::Done);
        }
    };
    let Ok(flow) = serde_json::from_value::<Flow>(source.flow) else {
        tracing::warn!(%account_id, flow_version_id = %source.flow_version_id, "lookup flow cannot be decoded");
        fail.record(conn, "stored flow version is not a valid flow")
            .await?;
        return Ok(Outcome::Done);
    };
    let state = RunState {
        status: RunStatus::Running,
        current_node: Some(payload.node_id),
        visits: execution::visits_from_json(source.visits),
    };
    let snapshot = ContactSnapshot {
        username: contact::identity(
            conn,
            account_id,
            payload.contact_id,
            payload.channel_account_id,
        )
        .await?
        .and_then(|(_, username)| username),
    };
    let input = Input::Facts {
        node: payload.node_id,
        facts: Facts {
            follow_status: Some(status),
        },
    };
    let step = match step(&flow, &state, &snapshot, input) {
        Ok(step) => step,
        Err(error) => {
            fail.record(conn, &error.to_string()).await?;
            return Ok(Outcome::Done);
        }
    };
    let visits = execution::visits_to_json(&step.state.visits);
    let wait_seq = run::advance(
        conn,
        account_id,
        payload.run_id,
        run::Advance {
            status: step.state.status.as_str(),
            current_node_id: step.state.current_node,
            ended: !step.state.status.is_active(),
            visits: &visits,
            error: None,
        },
        now,
    )
    .await?;
    // A comment-started run that has not used its private reply yet still
    // answers the comment.
    let comment = match &source.origin_comment_id {
        Some(id) if !source.private_reply_used => {
            inbound::find_comment(conn, account_id, id).await?
        }
        _ => None,
    };
    let policy = routing::policy(conn, account_id).await?;
    execution::apply(
        ctx,
        conn,
        execution::Execution {
            account_id,
            run_id: payload.run_id,
            flow_version_id: source.flow_version_id,
            channel_account_id: payload.channel_account_id,
            contact_id: payload.contact_id,
            comment: comment.as_ref(),
            done: u32::try_from(source.steps).unwrap_or(u32::MAX),
            wait_seq,
        },
        &policy,
        step,
    )
    .await?;
    Ok(Outcome::Done)
}

/// Fails a run at its condition, with the reason Activity shows.
struct Failed {
    account_id: Uuid,
    payload: Payload,
    visits: serde_json::Value,
    now: chrono::DateTime<chrono::Utc>,
}

impl Failed {
    async fn record(&self, conn: &mut PgConnection, reason: &str) -> Result<()> {
        let Failed {
            account_id,
            payload,
            now,
            ..
        } = *self;
        tracing::warn!(%account_id, run_id = %payload.run_id, reason, "lookup failed");
        run::advance(
            conn,
            account_id,
            payload.run_id,
            run::Advance {
                status: RunStatus::Failed.as_str(),
                current_node_id: Some(payload.node_id),
                ended: true,
                visits: &self.visits,
                error: Some(reason),
            },
            now,
        )
        .await?;
        Ok(())
    }
}
