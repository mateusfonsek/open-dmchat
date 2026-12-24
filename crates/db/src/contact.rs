//! Contacts and their channel identities.

use chrono::{DateTime, Utc};
use sqlx::PgConnection;
use uuid::Uuid;

/// Finds or creates the contact behind a channel identity and records the
/// inbound activity. Returns the contact id. Safe under concurrent calls for
/// the same identity.
pub async fn upsert_from_inbound(
    conn: &mut PgConnection,
    account_id: Uuid,
    channel_account_id: Uuid,
    external_id: &str,
    username: Option<&str>,
    now: DateTime<Utc>,
) -> sqlx::Result<Uuid> {
    let contact_id = upsert(
        &mut *conn,
        account_id,
        channel_account_id,
        external_id,
        username,
        now,
    )
    .await?;
    sqlx::query(
        "UPDATE contact SET last_inbound_at = greatest(last_inbound_at, $3)
          WHERE account_id = $1 AND id = $2",
    )
    .bind(account_id)
    .bind(contact_id)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    Ok(contact_id)
}

/// Finds or creates the contact behind a channel identity without recording
/// inbound activity (e.g. the recipient of a message the account sent).
pub async fn upsert(
    conn: &mut PgConnection,
    account_id: Uuid,
    channel_account_id: Uuid,
    external_id: &str,
    username: Option<&str>,
    now: DateTime<Utc>,
) -> sqlx::Result<Uuid> {
    // Serialise first contact creation for one identity.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(format!(
            "contact-identity:{channel_account_id}:{external_id}"
        ))
        .execute(&mut *conn)
        .await?;
    let existing: Option<Uuid> = sqlx::query_scalar(
        "UPDATE contact_identity SET username = coalesce($4, username)
          WHERE account_id = $1 AND channel_account_id = $2 AND external_id = $3
         RETURNING contact_id",
    )
    .bind(account_id)
    .bind(channel_account_id)
    .bind(external_id)
    .bind(username)
    .fetch_optional(&mut *conn)
    .await?;
    let contact_id = match existing {
        Some(id) => id,
        None => {
            let id = Uuid::new_v4();
            sqlx::query("INSERT INTO contact (id, account_id, created_at) VALUES ($1, $2, $3)")
                .bind(id)
                .bind(account_id)
                .bind(now)
                .execute(&mut *conn)
                .await?;
            sqlx::query(
                "INSERT INTO contact_identity
                        (id, account_id, contact_id, channel_account_id, external_id, username, created_at)
                 VALUES ($1, $2, $3, $4, $5, $6, $7)",
            )
            .bind(Uuid::new_v4())
            .bind(account_id)
            .bind(id)
            .bind(channel_account_id)
            .bind(external_id)
            .bind(username)
            .bind(now)
            .execute(&mut *conn)
            .await?;
            id
        }
    };
    Ok(contact_id)
}

/// The contact's identity on a channel account: `(external id, username)`.
pub async fn identity(
    conn: &mut PgConnection,
    account_id: Uuid,
    contact_id: Uuid,
    channel_account_id: Uuid,
) -> sqlx::Result<Option<(String, Option<String>)>> {
    sqlx::query_as(
        "SELECT external_id, username FROM contact_identity
          WHERE account_id = $1 AND contact_id = $2 AND channel_account_id = $3",
    )
    .bind(account_id)
    .bind(contact_id)
    .bind(channel_account_id)
    .fetch_optional(conn)
    .await
}

/// Until when automations are paused for the contact.
pub async fn paused_until(
    conn: &mut PgConnection,
    account_id: Uuid,
    contact_id: Uuid,
) -> sqlx::Result<Option<DateTime<Utc>>> {
    sqlx::query_scalar("SELECT paused_until FROM contact WHERE account_id = $1 AND id = $2")
        .bind(account_id)
        .bind(contact_id)
        .fetch_optional(conn)
        .await
        .map(Option::flatten)
}

/// Pauses automations for the contact until `until` (a human reply). An
/// existing pause is only ever extended.
pub async fn pause(
    conn: &mut PgConnection,
    account_id: Uuid,
    contact_id: Uuid,
    until: DateTime<Utc>,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE contact SET paused_until = greatest(paused_until, $3)
          WHERE account_id = $1 AND id = $2",
    )
    .bind(account_id)
    .bind(contact_id)
    .bind(until)
    .execute(conn)
    .await?;
    Ok(())
}

/// Ends the contact's pause, if any. Returns `false` when the Account has no
/// such contact.
///
/// Safe without the contact's lock (ADR-0004): this and [`pause`] are single
/// updates of one column, so the row lock puts them in order and the later
/// one wins. A human reply handled after the resume pauses the contact again.
pub async fn resume(
    conn: &mut PgConnection,
    account_id: Uuid,
    contact_id: Uuid,
) -> sqlx::Result<bool> {
    let updated =
        sqlx::query("UPDATE contact SET paused_until = NULL WHERE account_id = $1 AND id = $2")
            .bind(account_id)
            .bind(contact_id)
            .execute(conn)
            .await?;
    Ok(updated.rows_affected() > 0)
}
