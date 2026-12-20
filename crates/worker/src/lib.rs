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
use dmchat_jobs::{Clock, Job, JobStatus, kind};
use sqlx::PgPool;

pub use config::WorkerConfig;

/// How long a claimed job is leased before another worker may take it over.
pub const LEASE: Duration = Duration::minutes(5);

/// Everything job handlers need.
#[derive(Clone)]
pub struct WorkerContext {
    pub pool: PgPool,
    pub clock: Arc<dyn Clock>,
    pub graph: Arc<dyn GraphApi>,
}

/// What a handler wants done with its job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Finished.
    Done,
    /// Run the same job again at the given time without consuming an attempt
    /// (busy contact lock, next run of a periodic job).
    RunAgainAt(DateTime<Utc>),
}

/// Report of one job handled by [`run_once`].
#[derive(Debug, Clone)]
pub struct Handled {
    pub job: Job,
    /// The handler's outcome, or its error message when the attempt failed.
    pub result: Result<Outcome, String>,
}

/// Inserts the periodic system jobs if they are missing. Called at startup.
pub async fn schedule_system_jobs(ctx: &WorkerContext) -> Result<()> {
    dmchat_jobs::ensure_scheduled(&ctx.pool, kind::PURGE, ctx.clock.now()).await?;
    Ok(())
}

/// Claims and handles one ready job. Returns `None` when no job is ready.
pub async fn run_once(ctx: &WorkerContext) -> Result<Option<Handled>> {
    let Some(job) = dmchat_jobs::claim(&ctx.pool, ctx.clock.now(), LEASE).await? else {
        return Ok(None);
    };
    let result = handlers::dispatch(ctx, &job).await;
    let now = ctx.clock.now();
    let result = match result {
        Ok(Outcome::Done) => {
            dmchat_jobs::complete(&ctx.pool, job.id, now).await?;
            Ok(Outcome::Done)
        }
        Ok(Outcome::RunAgainAt(at)) => {
            dmchat_jobs::reschedule(&ctx.pool, job.id, at, now).await?;
            Ok(Outcome::RunAgainAt(at))
        }
        Err(error) => {
            let message = format!("{error:#}");
            let status = dmchat_jobs::fail(&ctx.pool, &job, &message, now).await?;
            if status == JobStatus::Failed {
                tracing::error!(job_id = job.id, kind = %job.kind, error = %message, "job failed for good");
            } else {
                tracing::warn!(job_id = job.id, kind = %job.kind, error = %message, "job attempt failed");
            }
            Err(message)
        }
    };
    Ok(Some(Handled { job, result }))
}

/// Polls the queue until `shutdown` resolves.
pub async fn run(
    ctx: WorkerContext,
    poll_interval: StdDuration,
    shutdown: impl Future<Output = ()>,
) -> Result<()> {
    schedule_system_jobs(&ctx).await?;
    tokio::pin!(shutdown);
    loop {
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
