//! Job handlers, one module per job kind.

mod process_raw_event;
mod purge;

use anyhow::{Result, bail};
use dmchat_jobs::{Job, kind};

use crate::{Outcome, WorkerContext};

pub async fn dispatch(ctx: &WorkerContext, job: &Job) -> Result<Outcome> {
    match job.kind.as_str() {
        kind::PROCESS_RAW_EVENT => process_raw_event::handle(ctx, job).await,
        kind::PURGE => purge::handle(ctx).await,
        other => bail!("unknown job kind {other:?}"),
    }
}
