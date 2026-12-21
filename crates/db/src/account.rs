//! Accounts and their channel accounts.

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
pub struct Credentials {
    pub channel_account_id: Uuid,
    /// The Instagram account id.
    pub external_id: String,
    /// Client business id: the token's encryption context.
    pub business: String,
    pub encrypted_token: Vec<u8>,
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
    let row: Option<(Uuid, String, String, Vec<u8>, bool)> = sqlx::query_as(
        "SELECT c.id, c.external_id, b.client_business_id, b.encrypted_token,
                a.status = 'disconnected' OR b.status = 'broken'
           FROM channel_account c
           JOIN account a ON a.id = c.account_id
           JOIN business_connection b ON b.id = c.business_connection_id
          WHERE c.account_id = $1
          FOR SHARE OF c",
    )
    .bind(account_id)
    .fetch_optional(conn)
    .await?;
    Ok(row.map(
        |(channel_account_id, external_id, business, encrypted_token, disconnected)| Credentials {
            channel_account_id,
            external_id,
            business,
            encrypted_token,
            disconnected,
        },
    ))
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
