//! What the routing policy needs to know about a contact, loaded under the
//! contact's lock (ADR-0004).

use anyhow::{Context, Result};
use chrono::{DateTime, Duration, Utc};
use dmchat_core::route::{ContactState, Policy};
use dmchat_db::{account, contact, run};
use sqlx::PgConnection;
use uuid::Uuid;

/// The Account's routing policy, from its settings.
pub async fn policy(conn: &mut PgConnection, account_id: Uuid) -> Result<Policy> {
    let settings = account::settings(conn, account_id)
        .await?
        .context("Account not found")?;
    let positive = |value: i32| u32::try_from(value).unwrap_or(0);
    Ok(Policy {
        human_reply_pause: Duration::hours(settings.human_reply_pause_hours.into()),
        max_steps_per_run: positive(settings.max_steps_per_run),
        max_runs_per_contact_per_hour: positive(settings.max_runs_per_contact_per_hour),
    })
}

/// The contact's routing state as of `now`.
pub async fn contact_state(
    conn: &mut PgConnection,
    account_id: Uuid,
    contact_id: Uuid,
    now: DateTime<Utc>,
) -> Result<ContactState> {
    let policy = policy(conn, account_id).await?;
    let runs = run::count_since(conn, account_id, contact_id, now - Duration::hours(1)).await?;
    Ok(ContactState {
        now,
        paused_until: contact::paused_until(conn, account_id, contact_id).await?,
        active_run: run::active_for_contact(conn, account_id, contact_id).await?,
        runs_in_last_hour: u32::try_from(runs).unwrap_or(u32::MAX),
        policy,
    })
}
