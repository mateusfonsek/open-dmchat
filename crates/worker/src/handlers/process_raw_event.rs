//! Routes a stored webhook delivery to the Accounts it addresses.
//!
//! Each entry is mapped to a channel account by its `entry[].id`. Entries for
//! unknown Instagram accounts or disconnected Accounts are dropped: they are
//! kept in `raw_event` for debugging and never processed further. A delivery
//! with no routable entry is marked `dropped`.
//!
//! Each event of a routed entry is then recorded for its Account: comments by
//! the Instagram account itself are ignored (or automations would loop on
//! their own public replies), the author becomes a contact, the comment is
//! stored once per comment id (duplicate deliveries stop here) and a
//! `process_comment` job is queued on the contact's partition. Taps and
//! echoes are recorded once per message id, with a `process_message` job
//! on the contact's partition.

use anyhow::{Context, Result};
use dmchat_channel_instagram::webhook;
use dmchat_channel_sdk::{ChannelEvent, ChannelKind, CommentCreated, WebhookEntry};
use dmchat_db::{
    account::{self, AccountStatus, ChannelAccountRoute},
    contact,
    inbound::{self, NewComment, NewMessage},
    raw_event::{self, RawEventStatus},
};
use dmchat_jobs::{Job, NewJob, contact_partition_key, kind};
use serde_json::json;
use sqlx::{Connection, PgConnection};

use crate::{Outcome, WorkerContext};

pub async fn handle(ctx: &WorkerContext, conn: &mut PgConnection, job: &Job) -> Result<Outcome> {
    let raw_event_id = job
        .payload
        .get("raw_event_id")
        .and_then(|v| v.as_i64())
        .context("payload has no raw_event_id")?;

    let destination = job.payload.get("destination").and_then(|v| v.as_str());
    let Some(event) = raw_event::find(&mut *conn, raw_event_id).await? else {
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
        if destination.is_some_and(|id| id != entry.channel_account_id) {
            continue;
        }
        let route = account::find_route(
            &mut *conn,
            ChannelKind::Instagram.as_str(),
            &entry.channel_account_id,
        )
        .await?;
        match route {
            Some(route) if route.account_status == AccountStatus::Active => {
                tracing::debug!(raw_event_id, account_id = %route.account_id, "entry routed");
                record_events(ctx, conn, &route, entry).await?;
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

    raw_event::finish_dispatch(conn, raw_event_id, routed > 0, ctx.clock.now()).await?;
    Ok(Outcome::Done)
}

/// Records the entry's events inside the Account's scope, then restores the
/// caller's scope so the system job can still complete its own claim.
async fn record_events(
    ctx: &WorkerContext,
    conn: &mut PgConnection,
    route: &ChannelAccountRoute,
    entry: &WebhookEntry,
) -> Result<()> {
    let previous: String =
        sqlx::query_scalar("SELECT coalesce(current_setting('app.account_id', true), '')")
            .fetch_one(&mut *conn)
            .await?;
    let mut scoped = conn.begin().await?;
    account::scope(&mut scoped, route.account_id).await?;
    for event in webhook::events(entry) {
        match event {
            Ok(ChannelEvent::CommentCreated(comment)) => {
                if comment.from_id == entry.channel_account_id {
                    tracing::debug!(account_id = %route.account_id, "ignoring the account's own comment");
                    continue;
                }
                record_comment(ctx, &mut scoped, route, &comment).await?;
            }
            Ok(ChannelEvent::MessageEchoed(echo)) => {
                record_message(ctx, &mut scoped, route, &echo.to_id, &echo.mid, None).await?;
            }
            Ok(ChannelEvent::ButtonTapped(tap)) => {
                record_message(
                    ctx,
                    &mut scoped,
                    route,
                    &tap.from_id,
                    &tap.mid,
                    Some(&tap.payload),
                )
                .await?;
            }
            Err(error) => {
                tracing::warn!(account_id = %route.account_id, %error, "skipping a malformed event");
            }
        }
    }
    sqlx::query("SELECT set_config('app.account_id', $1, true)")
        .bind(previous)
        .execute(&mut *scoped)
        .await?;
    scoped.commit().await?;
    Ok(())
}

async fn record_comment(
    ctx: &WorkerContext,
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    route: &ChannelAccountRoute,
    comment: &CommentCreated,
) -> Result<()> {
    let now = ctx.clock.now();
    // A redelivered comment must not touch the contact: upsert it in a
    // savepoint and roll that back when the comment was already recorded.
    let mut attempt = tx.begin().await?;
    let contact_id = contact::upsert_from_inbound(
        &mut attempt,
        route.account_id,
        route.channel_account_id,
        &comment.from_id,
        comment.from_username.as_deref(),
        now,
    )
    .await?;
    let recorded = inbound::insert_comment(
        &mut attempt,
        route.account_id,
        NewComment {
            channel_account_id: route.channel_account_id,
            contact_id,
            comment_id: &comment.comment_id,
            media_id: &comment.media_id,
            parent_id: comment.parent_id.as_deref(),
            text: &comment.text,
        },
        now,
    )
    .await?;
    if recorded.is_some() {
        attempt.commit().await?;
    } else {
        attempt.rollback().await?;
    }
    let Some(comment_event_id) = recorded else {
        tracing::debug!(account_id = %route.account_id, "duplicate comment delivery");
        return Ok(());
    };
    dmchat_jobs::enqueue(
        tx,
        NewJob::system(
            kind::PROCESS_COMMENT,
            json!({ "comment_event_id": comment_event_id }),
            now,
        )
        .account(route.account_id)
        .partition(contact_partition_key(route.account_id, contact_id)),
        now,
    )
    .await?;
    Ok(())
}

async fn record_message(
    ctx: &WorkerContext,
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    route: &ChannelAccountRoute,
    external_id: &str,
    mid: &str,
    tap_payload: Option<&str>,
) -> Result<()> {
    let now = ctx.clock.now();
    // The recipient may be new (the owner wrote first); an echo is not
    // inbound activity, so the messaging window is not touched.
    let mut attempt = tx.begin().await?;
    let contact_id = if tap_payload.is_some() {
        contact::upsert_from_inbound(
            &mut attempt,
            route.account_id,
            route.channel_account_id,
            external_id,
            None,
            now,
        )
        .await?
    } else {
        contact::upsert(
            &mut attempt,
            route.account_id,
            route.channel_account_id,
            external_id,
            None,
            now,
        )
        .await?
    };
    let recorded = inbound::insert_message(
        &mut attempt,
        route.account_id,
        NewMessage {
            channel_account_id: route.channel_account_id,
            contact_id,
            mid,
            tap_payload,
        },
        now,
    )
    .await?;
    if recorded.is_some() {
        attempt.commit().await?;
    } else {
        attempt.rollback().await?;
    }
    let Some(message_event_id) = recorded else {
        tracing::debug!(account_id = %route.account_id, "duplicate messaging delivery");
        return Ok(());
    };
    dmchat_jobs::enqueue(
        tx,
        NewJob::system(
            kind::PROCESS_MESSAGE,
            json!({ "message_event_id": message_event_id }),
            now,
        )
        .account(route.account_id)
        .partition(contact_partition_key(route.account_id, contact_id)),
        now,
    )
    .await?;
    Ok(())
}
