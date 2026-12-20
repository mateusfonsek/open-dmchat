//! Routes a stored webhook delivery to the Accounts it addresses.
//!
//! Each entry is mapped to a channel account by its `entry[].id`. Entries for
//! unknown Instagram accounts or disconnected Accounts are dropped: they are
//! kept in `raw_event` for debugging and never processed further. A delivery
//! with no routable entry is marked `dropped`.

use anyhow::{Context, Result};
use dmchat_channel_instagram::webhook;
use dmchat_channel_sdk::ChannelKind;
use dmchat_db::{
    account::{self, AccountStatus},
    raw_event::{self, RawEventStatus},
};
use dmchat_jobs::Job;
use sqlx::PgConnection;

use crate::{Outcome, WorkerContext};

pub async fn handle(ctx: &WorkerContext, conn: &mut PgConnection, job: &Job) -> Result<Outcome> {
    let raw_event_id = job
        .payload
        .get("raw_event_id")
        .and_then(|v| v.as_i64())
        .context("payload has no raw_event_id")?;

    // Row lock: a second handler of the same delivery waits, then sees it handled.
    let Some(event) = raw_event::find_for_update(&mut *conn, raw_event_id).await? else {
        tracing::warn!(raw_event_id, "raw event no longer exists");
        return Ok(Outcome::Done);
    };
    if event.status != RawEventStatus::Pending {
        // Already handled by an earlier attempt.
        return Ok(Outcome::Done);
    }

    let entries = match webhook::entries(&event.payload) {
        Ok(entries) => entries,
        Err(error) => {
            tracing::warn!(raw_event_id, %error, "dropping a delivery that is not an Instagram delivery");
            Vec::new()
        }
    };
    let entries: Vec<_> = entries
        .into_iter()
        .filter_map(|entry| {
            entry
                .map_err(|error| tracing::warn!(raw_event_id, %error, "skipping a malformed entry"))
                .ok()
        })
        .collect();

    let mut routed = 0;
    for entry in &entries {
        let route = account::find_route(
            &mut *conn,
            ChannelKind::Instagram.as_str(),
            &entry.channel_account_id,
        )
        .await?;
        match route {
            Some(route) if route.account_status == AccountStatus::Active => {
                // Parsing into normalised events and routing them to
                // automations is added by the tickets that handle each event.
                tracing::debug!(raw_event_id, account_id = %route.account_id, "entry routed");
                routed += 1;
            }
            Some(route) => {
                tracing::info!(raw_event_id, account_id = %route.account_id, "dropping entry for a disconnected Account");
            }
            None => {
                tracing::info!(
                    raw_event_id,
                    "dropping entry for an unknown Instagram account"
                );
            }
        }
    }

    let status = if routed > 0 {
        RawEventStatus::Processed
    } else {
        RawEventStatus::Dropped
    };
    raw_event::mark(&mut *conn, raw_event_id, status, ctx.clock.now()).await?;
    Ok(Outcome::Done)
}
