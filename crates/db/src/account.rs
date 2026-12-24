//! Accounts and their channel accounts.

use chrono::{DateTime, Duration, Utc};
use sqlx::{Connection, PgConnection, PgPool, Postgres, Transaction};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountStatus {
    Active,
    Disconnected,
}

impl AccountStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            AccountStatus::Active => "active",
            AccountStatus::Disconnected => "disconnected",
        }
    }

    fn parse(value: &str) -> Self {
        match value {
            "active" => AccountStatus::Active,
            "disconnected" => AccountStatus::Disconnected,
            other => panic!("unknown account status {other:?}"),
        }
    }
}

/// The Account a webhook entry is addressed to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelAccountRoute {
    pub account_id: Uuid,
    pub channel_account_id: Uuid,
    pub account_status: AccountStatus,
}

/// Finds the channel account with the given platform id.
///
/// System code: used before an event is attributed to an Account.
pub async fn find_route(
    conn: &mut PgConnection,
    channel: &str,
    external_id: &str,
) -> sqlx::Result<Option<ChannelAccountRoute>> {
    // Roll back the lookup savepoint to restore the caller's RLS settings.
    let mut lookup = conn.begin().await?;
    sqlx::query("SET LOCAL app.identity_system = 'on'")
        .execute(&mut *lookup)
        .await?;
    let row: Option<(Uuid, Uuid, String)> = sqlx::query_as(
        "SELECT a.id,c.id,CASE WHEN b.status='broken' THEN 'disconnected' ELSE a.status END
           FROM channel_account c JOIN account a ON a.id=c.account_id
           LEFT JOIN business_connection b ON b.id=c.business_connection_id
          WHERE c.channel=$1 AND c.external_id=$2",
    )
    .bind(channel)
    .bind(external_id)
    .fetch_optional(&mut *lookup)
    .await?;
    lookup.rollback().await?;
    Ok(row.map(
        |(account_id, channel_account_id, status)| ChannelAccountRoute {
            account_id,
            channel_account_id,
            account_status: AccountStatus::parse(&status),
        },
    ))
}

pub(crate) async fn identity_transaction(
    pool: &PgPool,
) -> sqlx::Result<Transaction<'static, Postgres>> {
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL app.identity_system = 'on'")
        .execute(&mut *tx)
        .await?;
    Ok(tx)
}

pub async fn scope(tx: &mut Transaction<'_, Postgres>, id: Uuid) -> sqlx::Result<()> {
    sqlx::query("SELECT set_config('app.account_id',$1,true)")
        .bind(id.to_string())
        .execute(&mut **tx)
        .await?;
    Ok(())
}

pub async fn begin(pool: &PgPool, id: Uuid) -> sqlx::Result<Transaction<'static, Postgres>> {
    let mut tx = pool.begin().await?;
    scope(&mut tx, id).await?;
    Ok(tx)
}

#[derive(sqlx::FromRow)]
pub struct Summary {
    pub id: Uuid,
    pub username: String,
    pub picture: Option<String>,
    pub disconnected: bool,
}

pub async fn summary(pool: &PgPool, id: Uuid) -> sqlx::Result<Summary> {
    let mut tx = begin(pool, id).await?;
    let row = sqlx::query_as(
        "SELECT a.id,c.username,c.picture,
        a.status='disconnected' OR b.status='broken' AS disconnected
        FROM account a JOIN channel_account c ON c.account_id=a.id
        JOIN business_connection b ON b.id=c.business_connection_id WHERE a.id=$1",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(row)
}

/// What a Graph call on behalf of an Account needs.
#[derive(sqlx::FromRow)]
pub struct Credentials {
    pub channel_account_id: Uuid,
    /// The Instagram account id.
    pub external_id: String,
    /// Client business id: the token's encryption context.
    pub business: String,
    pub encrypted_token: Vec<u8>,
    pub broken: bool,
    /// The Account is disconnected or its Business connection is broken.
    pub disconnected: bool,
}

/// The Account's channel account and the token of the Business connection
/// it currently points to. Run inside the Account's scope. The channel
/// account row is locked (`FOR SHARE`) until the transaction ends, so a
/// sign-in cannot reassign it to another Business connection while the
/// caller uses these credentials.
pub async fn credentials(
    conn: &mut PgConnection,
    account_id: Uuid,
) -> sqlx::Result<Option<Credentials>> {
    locked_credentials(conn, account_id, "FOR SHARE OF c").await
}

/// A throttled completion will update this row. Take the write lock directly
/// so concurrent completions never have to upgrade two shared locks.
pub async fn credentials_for_cooldown(
    conn: &mut PgConnection,
    account_id: Uuid,
) -> sqlx::Result<Option<Credentials>> {
    locked_credentials(conn, account_id, "FOR NO KEY UPDATE OF c").await
}

async fn locked_credentials(
    conn: &mut PgConnection,
    account_id: Uuid,
    lock: &str,
) -> sqlx::Result<Option<Credentials>> {
    sqlx::query_as(&format!(
        "SELECT c.id AS channel_account_id, c.external_id, b.client_business_id AS business, b.encrypted_token,
                b.status = 'broken' AS broken,
                a.status = 'disconnected' OR b.status = 'broken' AS disconnected
           FROM channel_account c
           JOIN account a ON a.id = c.account_id
           JOIN business_connection b ON b.id = c.business_connection_id
          WHERE c.account_id = $1
          {lock}",
    ))
    .bind(account_id)
    .fetch_optional(conn)
    .await
}

/// Only invalidate the grant used for this request. A concurrent sign-in
/// replaces the ciphertext even when Meta returns the same token.
pub async fn break_connection(
    conn: &mut PgConnection,
    account_id: Uuid,
    grant: &Credentials,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE business_connection b SET status='broken'
        FROM channel_account c WHERE c.account_id=$1 AND c.business_connection_id=b.id
        AND b.client_business_id=$2 AND b.encrypted_token=$3",
    )
    .bind(account_id)
    .bind(&grant.business)
    .bind(&grant.encrypted_token)
    .execute(conn)
    .await?;
    Ok(())
}

/// Claim filtering is optimistic. Serialize competing workers for the same
/// Instagram account here, in the transaction reserving the outbound message.
pub async fn reserve_send_slot(
    conn: &mut PgConnection,
    account_id: Uuid,
    now: DateTime<Utc>,
    interval: Duration,
    burst: std::num::NonZeroU16,
) -> sqlx::Result<SendSlot> {
    let app_resume: Option<DateTime<Utc>> =
        sqlx::query_scalar("SELECT resume_at FROM app_throttle")
            .fetch_optional(&mut *conn)
            .await?;
    if let Some(resume_at) = app_resume.filter(|at| *at > now) {
        return Ok(SendSlot::Wait(resume_at));
    }
    let slot = sqlx::query_as::<_, (Option<DateTime<Utc>>, Option<DateTime<Utc>>)>(
        "SELECT next_send_at, slow_until
         FROM channel_account WHERE account_id=$1 FOR UPDATE SKIP LOCKED",
    )
    .bind(account_id)
    .fetch_optional(&mut *conn)
    .await?;
    let Some((next, slow_until)) = slot else {
        // Skipped rows are invisible here; tell "busy" from "missing".
        let exists: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM channel_account WHERE account_id=$1)")
                .bind(account_id)
                .fetch_one(&mut *conn)
                .await?;
        return Ok(if exists {
            SendSlot::Wait(now + Duration::seconds(1))
        } else {
            SendSlot::Missing
        });
    };
    if let Some(at) = next.filter(|at| *at > now) {
        return Ok(SendSlot::Wait(at));
    }
    // A past next_send_at represents saved intervals. Keep at most burst - 1
    // in addition to the current slot, and spend exactly one per reservation.
    // slow_sends advances the account clock to its cooldown boundary. Apply
    // the app boundary lazily so code 4 needs no update across all Accounts.
    // The half-speed recovery period earns no burst credit either.
    let next = if slow_until.is_some_and(|until| until > now) {
        now + interval * 2
    } else {
        let oldest = now - interval * (i32::from(burst.get()) - 1);
        let available = next.max(app_resume).max(slow_until).unwrap_or(oldest);
        available.max(oldest) + interval
    };
    sqlx::query("UPDATE channel_account SET next_send_at=$2 WHERE account_id=$1")
        .bind(account_id)
        .bind(next)
        .execute(conn)
        .await?;
    Ok(SendSlot::Reserved)
}

/// Recheck committed pauses immediately before dispatch. Normal pacing
/// (next_send_at) already charged this request and must not block it.
pub async fn send_pause(
    conn: &mut PgConnection,
    account_id: Uuid,
    now: DateTime<Utc>,
) -> sqlx::Result<Option<DateTime<Utc>>> {
    let resume: Option<DateTime<Utc>> = sqlx::query_scalar(
        "SELECT greatest(send_paused_until, (SELECT resume_at FROM app_throttle))
           FROM channel_account WHERE account_id=$1",
    )
    .bind(account_id)
    .fetch_one(conn)
    .await?;
    Ok(resume.filter(|at| *at > now))
}

/// The answer of [`reserve_send_slot`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendSlot {
    /// This transaction may send now.
    Reserved,
    /// Paced, throttled or busy: try again at this time.
    Wait(DateTime<Utc>),
    /// The Account has no channel account: the message can never be sent.
    Missing,
}

/// Holds an Instagram account's sends until `resume_at`, then paces them at
/// half speed until `slow_until`.
pub async fn slow_sends(
    conn: &mut PgConnection,
    account_id: Uuid,
    resume_at: DateTime<Utc>,
    slow_until: DateTime<Utc>,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE channel_account SET next_send_at=greatest(next_send_at,$2),
                 send_paused_until=greatest(send_paused_until,$2),
                 slow_until=greatest(slow_until,$3) WHERE account_id=$1",
    )
    .bind(account_id)
    .bind(resume_at)
    .bind(slow_until)
    .execute(conn)
    .await?;
    Ok(())
}

/// App-wide throttling (Graph code 4) holds sends of every Instagram account.
pub async fn slow_app(conn: &mut PgConnection, resume_at: DateTime<Utc>) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO app_throttle (resume_at) VALUES ($1)
         ON CONFLICT (singleton) DO UPDATE
            SET resume_at = greatest(app_throttle.resume_at, excluded.resume_at)",
    )
    .bind(resume_at)
    .execute(conn)
    .await?;
    Ok(())
}

/// An Account's routing settings (ADR-0012).
#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::FromRow)]
pub struct Settings {
    /// How long a human reply pauses the contact (1–720).
    pub human_reply_pause_hours: i32,
    /// Loop guard: steps one run may execute (1–1000).
    pub max_steps_per_run: i32,
    /// Loop guard: runs one contact may start per hour (1–1000).
    pub max_runs_per_contact_per_hour: i32,
}

impl Settings {
    pub const PAUSE_HOURS: std::ops::RangeInclusive<i32> = 1..=720;
    pub const GUARD: std::ops::RangeInclusive<i32> = 1..=1000;
}

/// The Account's settings. Run inside the Account's scope.
pub async fn settings(conn: &mut PgConnection, account_id: Uuid) -> sqlx::Result<Option<Settings>> {
    sqlx::query_as(
        "SELECT human_reply_pause_hours, max_steps_per_run, max_runs_per_contact_per_hour
           FROM account WHERE id = $1",
    )
    .bind(account_id)
    .fetch_optional(conn)
    .await
}

/// Replaces the Account's settings (validated by the caller against the
/// ranges above; the database enforces them too). Run inside the Account's
/// scope.
pub async fn update_settings(
    conn: &mut PgConnection,
    account_id: Uuid,
    settings: Settings,
) -> sqlx::Result<Option<Settings>> {
    sqlx::query_as(
        "UPDATE account SET human_reply_pause_hours = $2, max_steps_per_run = $3,
                            max_runs_per_contact_per_hour = $4
          WHERE id = $1
         RETURNING human_reply_pause_hours, max_steps_per_run, max_runs_per_contact_per_hour",
    )
    .bind(account_id)
    .bind(settings.human_reply_pause_hours)
    .bind(settings.max_steps_per_run)
    .bind(settings.max_runs_per_contact_per_hour)
    .fetch_optional(conn)
    .await
}
