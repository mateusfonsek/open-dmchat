//! System operations over a sign-in's complete grant.
use crate::account::identity_transaction;
use chrono::{DateTime, Duration, Utc};
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

pub struct SharedAccount {
    pub external_id: String,
    pub username: String,
    pub picture: Option<String>,
}

/// Serialize only the short reconciliation step, after all network I/O.
/// This also orders concurrent first sign-ins for the same Instagram account
/// from different businesses.
pub async fn sign_in(
    pool: &PgPool,
    business: &str,
    ciphertext: &[u8],
    shared: &[SharedAccount],
    now: DateTime<Utc>,
    expires: DateTime<Utc>,
    previous: Option<Uuid>,
) -> sqlx::Result<Uuid> {
    let mut tx = identity_transaction(pool).await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('dmchat:sign-in',0))")
        .execute(&mut *tx)
        .await?;
    let connection: Uuid = sqlx::query_scalar(
        "INSERT INTO business_connection (id,client_business_id,encrypted_token,status)
         VALUES (gen_random_uuid(),$1,$2,'ok') ON CONFLICT (client_business_id)
         DO UPDATE SET encrypted_token=excluded.encrypted_token,status='ok' RETURNING id",
    )
    .bind(business)
    .bind(ciphertext)
    .fetch_one(&mut *tx)
    .await?;
    let mut ids = Vec::new();
    for account in shared {
        let id: Uuid = sqlx::query_scalar(
            "INSERT INTO account (id) VALUES (coalesce(
                (SELECT account_id FROM channel_account WHERE channel='instagram' AND external_id=$1),
                gen_random_uuid()))
             ON CONFLICT (id) DO UPDATE SET status='active' RETURNING id",
        )
        .bind(&account.external_id)
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO channel_account (id,account_id,channel,external_id,username,picture,business_connection_id,subscribed_at)
             VALUES (gen_random_uuid(),$1,'instagram',$2,$3,$4,$5,$6)
             ON CONFLICT (account_id) DO UPDATE SET username=$3,picture=$4,business_connection_id=$5,subscribed_at=$6",
        )
        .bind(id)
        .bind(&account.external_id)
        .bind(&account.username)
        .bind(&account.picture)
        .bind(connection)
        .bind(now)
        .execute(&mut *tx)
        .await?;
        ids.push(id);
    }
    sqlx::query(
        "UPDATE account a SET status='disconnected' FROM channel_account c
        WHERE a.id=c.account_id AND c.business_connection_id=$1 AND NOT (a.id=ANY($2))",
    )
    .bind(connection)
    .bind(&ids)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM session WHERE id_hash=sha256($1) OR expires_at <= $2")
        .bind(previous.map(|id| id.to_string().into_bytes()))
        .bind(now)
        .execute(&mut *tx)
        .await?;
    let session = Uuid::new_v4();
    sqlx::query("INSERT INTO session (id_hash,account_ids,expires_at,business_connection_id,created_at) VALUES (sha256($1),$2,$3,$4,$5)")
        .bind(session.to_string().as_bytes())
        .bind(ids)
        .bind(expires)
        .bind(connection)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(session)
}

pub async fn grants(
    pool: &PgPool,
    id: Uuid,
    now: DateTime<Utc>,
) -> sqlx::Result<Option<Vec<Uuid>>> {
    // A single sign-in grants every listed Account through the same connection.
    // Preserve grant order and same-business disconnections, including empty sets.
    let mut tx = identity_transaction(pool).await?;
    let ids = sqlx::query_scalar(
        "SELECT ARRAY(
             SELECT c.account_id FROM unnest(s.account_ids) WITH ORDINALITY AS g(id, position)
             JOIN channel_account c ON c.account_id=g.id
             WHERE c.business_connection_id=s.business_connection_id ORDER BY g.position
         ) FROM session s WHERE s.id_hash=sha256($1) AND s.expires_at>$2",
    )
    .bind(id.to_string().as_bytes())
    .bind(now)
    .fetch_optional(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(ids)
}

/// Moves a valid session's end to `expires`, if it now ends before `due`, but
/// never past `limit` from the sign-in. Returns the new end if it moved. An
/// expired session is never brought back.
pub async fn renew(
    pool: &PgPool,
    id: Uuid,
    now: DateTime<Utc>,
    due: DateTime<Utc>,
    expires: DateTime<Utc>,
    limit: Duration,
) -> sqlx::Result<Option<DateTime<Utc>>> {
    sqlx::query_scalar(
        "UPDATE session SET expires_at = least($4, created_at + make_interval(secs => $5))
          WHERE id_hash = sha256($1) AND expires_at > $2 AND expires_at < $3
            AND expires_at < created_at + make_interval(secs => $5)
         RETURNING expires_at",
    )
    .bind(id.to_string().as_bytes())
    .bind(now)
    .bind(due)
    .bind(expires)
    .bind(limit.num_seconds() as f64)
    .fetch_optional(pool)
    .await
}

pub async fn sign_out(pool: &PgPool, id: Uuid) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM session WHERE id_hash=sha256($1)")
        .bind(id.to_string().as_bytes())
        .execute(pool)
        .await?;
    Ok(())
}

/// The outcome of [`authorize`].
pub enum Access {
    /// No valid session.
    NoSession,
    /// The session does not grant this Account.
    NotGranted,
    /// A transaction scoped to the Account. The grant was checked inside it
    /// and the Account's channel account is locked against reassignment
    /// (`FOR SHARE`) until it ends, so credentials read or changes made in it
    /// belong to the Business connection that granted the session.
    Granted(Transaction<'static, Postgres>),
}

/// Checks that session `id` grants `account_id` and returns the Account's
/// scoped transaction. Commit it before calling Meta.
pub async fn authorize(
    pool: &PgPool,
    id: Uuid,
    account_id: Uuid,
    now: DateTime<Utc>,
) -> sqlx::Result<Access> {
    let mut tx = pool.begin().await?;
    let session: Option<(Vec<Uuid>, Uuid)> = sqlx::query_as(
        "SELECT account_ids, business_connection_id FROM session
          WHERE id_hash = sha256($1) AND expires_at > $2",
    )
    .bind(id.to_string().as_bytes())
    .bind(now)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((accounts, connection)) = session else {
        return Ok(Access::NoSession);
    };
    if !accounts.contains(&account_id) {
        return Ok(Access::NotGranted);
    }
    crate::account::scope(&mut tx, account_id).await?;
    let granted: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM channel_account
          WHERE account_id = $1 AND business_connection_id = $2
          FOR SHARE",
    )
    .bind(account_id)
    .bind(connection)
    .fetch_optional(&mut *tx)
    .await?;
    Ok(match granted {
        Some(_) => Access::Granted(tx),
        None => Access::NotGranted,
    })
}
