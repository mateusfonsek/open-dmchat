//! Periodic retention: raw events, the sent-message ledger and finished jobs
//! older than 30 days, and held events that leave the owner's list.
//! A single system job that reschedules itself every hour.

use anyhow::Result;
use chrono::Duration;
use dmchat_db::raw_event::{self, RETENTION_DAYS};
use sqlx::PgConnection;

use crate::{Outcome, WorkerContext};

pub const INTERVAL: Duration = Duration::hours(1);

pub async fn handle(ctx: &WorkerContext, conn: &mut PgConnection) -> Result<Outcome> {
    let now = ctx.clock.now();
    let cutoff = now - Duration::days(RETENTION_DAYS);
    let raw_events = raw_event::purge_received_before(&mut *conn, cutoff).await?;
    let sent_messages = dmchat_db::sent_message::purge_sent_before(&mut *conn, cutoff).await?;
    let held_events = dmchat_db::activity::expire_held_before(&mut *conn, cutoff, now).await?;
    let jobs =
        sqlx::query("DELETE FROM job WHERE status IN ('done', 'failed') AND updated_at < $1")
            .bind(cutoff)
            .execute(&mut *conn)
            .await?
            .rows_affected();
    tracing::info!(
        raw_events,
        sent_messages,
        held_events,
        jobs,
        "purged old rows"
    );
    Ok(Outcome::RunAgainAt(now + INTERVAL))
}
