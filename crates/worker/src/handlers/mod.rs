//! Job handlers, one module per job kind.
//!
//! A handler does its database work on the given transaction; the worker
//! commits it together with the job's state change.

mod execution;
mod process_comment;
mod process_message;
mod process_raw_event;
mod purge;
pub(crate) mod run_lookup;
pub(crate) mod send_outbound;

pub(crate) mod routing;

use anyhow::{Result, bail};
use chrono::Duration;
use dmchat_jobs::{Job, kind};
use sqlx::PgConnection;

use crate::{Outcome, WorkerContext};

/// A reserved Graph slot is checked again in a short transaction just
/// before dispatch. Commit that transaction before calling either adapter.
pub(crate) enum Prepared {
    Send(Box<send_outbound::Call>),
    Lookup(Box<run_lookup::Call>),
    Done(Outcome),
}

/// Singleton jobs that run forever, scheduled at worker startup.
pub const PERIODIC: [&str; 1] = [kind::PURGE];

/// Interval between cycles of a periodic job.
pub fn periodic_interval(kind: &str) -> Option<Duration> {
    match kind {
        kind::PURGE => Some(purge::INTERVAL),
        _ => None,
    }
}

pub async fn dispatch(ctx: &WorkerContext, conn: &mut PgConnection, job: &Job) -> Result<Outcome> {
    match job.kind.as_str() {
        kind::PROCESS_RAW_EVENT => process_raw_event::handle(ctx, conn, job).await,
        kind::PROCESS_COMMENT => process_comment::handle(ctx, conn, job).await,
        kind::PROCESS_MESSAGE => process_message::handle(ctx, conn, job).await,
        kind::PURGE => purge::handle(ctx, conn).await,
        other => bail!("unknown job kind {other:?}"),
    }
}
