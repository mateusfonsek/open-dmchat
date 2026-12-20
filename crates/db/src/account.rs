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
