//! DMChat background worker.
//!
//! [`run_once`] claims one ready job, dispatches it on its kind and records
//! the outcome. The `worker` binary calls it in a polling loop ([`run`]); the
//! test harness calls it until the queue is empty.

pub mod config;
mod handlers;

use std::{sync::Arc, time::Duration as StdDuration};

use anyhow::Result;
use chrono::{DateTime, Duration, Utc};
use dmchat_channel_instagram::graph::GraphApi;
use dmchat_jobs::{Clock, Job, JobError, JobStatus};
use sqlx::PgPool;

pub use config::WorkerConfig;

/// How long a claimed job is leased before another worker may take it over.
pub const LEASE: Duration = Duration::minutes(5);

/// Everything job handlers need.
#[derive(Clone)]
pub struct WorkerContext {
    /// Pick once when writing the outbox, so retries use the same text.
    pub choose_reply: fn(&[String]) -> Option<&String>,
    pub pool: PgPool,
    pub send_interval: Duration,
    pub send_burst: std::num::NonZeroU16,
    /// How long a throttled message keeps backing off before it fails.
    pub throttle_budget: Duration,
    pub clock: Arc<dyn Clock>,
    pub graph: Arc<dyn GraphApi>,
    /// Decrypts Business connection tokens for Graph calls.
    pub token_key: dmchat_db::token::TokenKey,
}

/// What a handler wants done with its job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Finished.
    Done,
    /// Commit a known rejection and charge the job retry budget together.
    Retry(&'static str),
    /// Charge an attempt with an explicit retry time instead of job backoff.
    RetryAt(&'static str, DateTime<Utc>),
    /// A periodic job finished this cycle: run it again at the given time
    /// with a fresh retry budget.
    RunAgainAt(DateTime<Utc>),
    /// Not done yet (e.g. busy contact lock): try again at the given time
    /// without consuming an attempt.
    Postpone(DateTime<Utc>),
}

/// Report of one job handled by [`run_once`].
#[derive(Debug, Clone)]
pub struct Handled {
    pub job: Job,
    /// The handler's outcome, or its error message when the attempt failed
    /// (including a claim lost to another worker after the lease expired).
    pub result: Result<Outcome, String>,
}

/// Inserts the periodic system jobs if they are missing. Called at startup.
pub async fn schedule_system_jobs(ctx: &WorkerContext) -> Result<()> {
    let now = ctx.clock.now();
    for kind in handlers::PERIODIC {
        dmchat_jobs::ensure_scheduled(&ctx.pool, kind, now, now).await?;
    }
    Ok(())
}

async fn begin_job(
    ctx: &WorkerContext,
    job: &Job,
) -> sqlx::Result<sqlx::Transaction<'static, sqlx::Postgres>> {
    match job.account_id {
        Some(id) => dmchat_db::account::begin(&ctx.pool, id).await,
        None => ctx.pool.begin().await,
    }
}

/// Claims and handles one ready job. Returns `None` when no job is ready.
///
/// Sends first commit a durable reservation before any network I/O.
/// The handler's remaining database work and the job's state change are committed in
/// one transaction, and the state change requires the job's current claim:
/// if the lease expired and another worker took the job over, only the
/// reservation survives.
pub async fn run_once(ctx: &WorkerContext) -> Result<Option<Handled>> {
    let Some(job) = dmchat_jobs::claim(&ctx.pool, ctx.clock.now(), LEASE).await? else {
        return Ok(None);
    };
    use dmchat_jobs::kind::{RUN_LOOKUP, SEND_OUTBOUND};
    use handlers::{Prepared, run_lookup, send_outbound};

    let mut tx = begin_job(ctx, &job).await?;
    let reserved = match job.kind.as_str() {
        SEND_OUTBOUND => send_outbound::reserve(ctx, &mut tx, &job).await,
        RUN_LOOKUP => run_lookup::reserve(ctx, &mut tx, &job).await,
        _ => handlers::dispatch(ctx, &mut tx, &job).await.map(Some),
    };
    let handled = match reserved {
        Ok(None) => {
            tx.commit().await?;
            tx = begin_job(ctx, &job).await?;
            let prepared = if job.kind == SEND_OUTBOUND {
                send_outbound::prepare(ctx, &mut tx, &job).await
            } else {
                run_lookup::prepare(ctx, &mut tx, &job).await
            };
            match prepared {
                Ok(Prepared::Send(call)) => {
                    tx.commit().await?;
                    let answer = send_outbound::call(ctx, &call).await;
                    tx = begin_job(ctx, &job).await?;
                    send_outbound::complete(ctx, &mut tx, &job, *call, answer).await
                }
                Ok(Prepared::Lookup(call)) => {
                    tx.commit().await?;
                    let answer = run_lookup::call(ctx, &call).await;
                    tx = begin_job(ctx, &job).await?;
                    run_lookup::complete(ctx, &mut tx, &job, *call, answer).await
                }
                Ok(Prepared::Done(outcome)) => Ok(outcome),
                Err(error) => Err(error),
            }
        }
        Ok(Some(outcome)) => Ok(outcome),
        Err(error) => Err(error),
    };
    let now = ctx.clock.now();
    let result = match handled {
        Ok(outcome) => {
            let applied = match &outcome {
                Outcome::Retry(reason) => dmchat_jobs::fail(&mut *tx, &job, reason, now)
                    .await
                    .map(|_| ()),
                Outcome::RetryAt(reason, at) => {
                    dmchat_jobs::fail_with_retry_at(&mut *tx, &job, reason, *at, now)
                        .await
                        .map(|_| ())
                }
                Outcome::Done => dmchat_jobs::complete(&mut *tx, &job, now).await,
                Outcome::RunAgainAt(at) => {
                    dmchat_jobs::run_again_at(&mut *tx, &job, *at, now).await
                }
                Outcome::Postpone(at) => dmchat_jobs::reschedule(&mut *tx, &job, *at, now).await,
            };
            match applied {
                Ok(()) => {
                    tx.commit().await?;
                    Ok(outcome)
                }
                Err(error) => {
                    tx.rollback().await?;
                    Err(lost_or_fatal(&job, error)?)
                }
            }
        }
        Err(error) => {
            tx.rollback().await?;
            let message = format!("{error:#}");
            let mut retry = begin_job(ctx, &job).await?;
            let failure = dmchat_jobs::fail(&mut *retry, &job, &message, now).await;
            if job.kind == dmchat_jobs::kind::SEND_OUTBOUND
                && let Ok(status) = &failure
            {
                // Nothing may stay `sending` once its job stops retrying.
                let retrying = *status != JobStatus::Failed;
                handlers::send_outbound::settle(&mut retry, &job, &error, retrying).await?;
            }
            retry.commit().await?;
            match failure {
                Ok(JobStatus::Failed) => {
                    tracing::error!(job_id = job.id, kind = %job.kind, error = %message, "job failed for good");
                    if let Some(interval) = handlers::periodic_interval(&job.kind) {
                        // A periodic job must never stop: start a new cycle.
                        dmchat_jobs::ensure_scheduled(&ctx.pool, &job.kind, now + interval, now)
                            .await?;
                    }
                }
                Ok(_) => {
                    tracing::warn!(job_id = job.id, kind = %job.kind, error = %message, "job attempt failed");
                }
                Err(error) => {
                    lost_or_fatal(&job, error)?;
                }
            }
            Err(message)
        }
    };
    Ok(Some(Handled { job, result }))
}

/// A lost claim is reported as this attempt's error; a database error aborts.
fn lost_or_fatal(job: &Job, error: JobError) -> Result<String> {
    match error {
        JobError::LostClaim(_) => {
            tracing::warn!(job_id = job.id, kind = %job.kind, "lease expired; another worker owns the job, attempt rolled back");
            Ok(error.to_string())
        }
        JobError::Db(error) => Err(error.into()),
    }
}

/// Polls the queue until `shutdown` resolves. Shutdown is checked before
/// every job, so a continuous backlog cannot delay it; the job in progress
/// always finishes first.
pub async fn run(
    ctx: WorkerContext,
    poll_interval: StdDuration,
    shutdown: impl Future<Output = ()>,
) -> Result<()> {
    schedule_system_jobs(&ctx).await?;
    tokio::pin!(shutdown);
    loop {
        tokio::select! {
            biased;
            _ = &mut shutdown => return Ok(()),
            _ = std::future::ready(()) => {}
        }
        let handled = match run_once(&ctx).await {
            Ok(handled) => handled.is_some(),
            Err(error) => {
                tracing::error!(error = %format!("{error:#}"), "worker loop error");
                false
            }
        };
        if handled {
            continue;
        }
        tokio::select! {
            _ = &mut shutdown => return Ok(()),
            _ = tokio::time::sleep(poll_interval) => {}
        }
    }
}
