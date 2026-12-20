//! Periodic retention: raw events and finished jobs older than 30 days.
//! A single system job that reschedules itself every hour.

use anyhow::Result;
use chrono::Duration;
use dmchat_db::raw_event::{self, RETENTION_DAYS};

use crate::{Outcome, WorkerContext};

pub const INTERVAL: Duration = Duration::hours(1);

pub async fn handle(ctx: &WorkerContext) -> Result<Outcome> {
    let now = ctx.clock.now();
    let cutoff = now - Duration::days(RETENTION_DAYS);
    let raw_events = raw_event::purge_received_before(&ctx.pool, cutoff).await?;
    let jobs =
        sqlx::query("DELETE FROM job WHERE status IN ('done', 'failed') AND updated_at < $1")
            .bind(cutoff)
            .execute(&ctx.pool)
            .await?
            .rows_affected();
    tracing::info!(raw_events, jobs, "purged old rows");
    Ok(Outcome::RunAgainAt(now + INTERVAL))
}
