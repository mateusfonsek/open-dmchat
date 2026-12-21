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
