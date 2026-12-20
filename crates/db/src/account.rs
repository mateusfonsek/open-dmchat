//! Accounts and their channel accounts.

use sqlx::PgExecutor;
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
pub async fn find_route<'e>(
    executor: impl PgExecutor<'e>,
    channel: &str,
    external_id: &str,
) -> sqlx::Result<Option<ChannelAccountRoute>> {
    let row: Option<(Uuid, Uuid, String)> = sqlx::query_as(
        "SELECT a.id, ca.id, a.status
           FROM channel_account ca
           JOIN account a ON a.id = ca.account_id
          WHERE ca.channel = $1 AND ca.external_id = $2",
    )
    .bind(channel)
    .bind(external_id)
    .fetch_optional(executor)
    .await?;
    Ok(row.map(
        |(account_id, channel_account_id, status)| ChannelAccountRoute {
            account_id,
            channel_account_id,
            account_status: AccountStatus::parse(&status),
        },
    ))
}
