//! Configuration from environment variables (documented in `.env.example`).

use std::{num::NonZeroU16, time::Duration};

use anyhow::{Context, Result};

pub const DEFAULT_SEND_INTERVAL: chrono::Duration = chrono::Duration::seconds(5);
pub const DEFAULT_SEND_BURST: NonZeroU16 = NonZeroU16::new(5).unwrap();
/// Meta's rate limits use rolling windows of up to an hour.
pub const DEFAULT_THROTTLE_BUDGET: chrono::Duration = chrono::Duration::hours(1);

#[derive(Clone)]
pub struct WorkerConfig {
    /// `DATABASE_URL`.
    pub database_url: String,
    /// `WORKER_POLL_INTERVAL_MS`, default 1000: pause when the queue is empty.
    pub poll_interval: Duration,
    /// `INSTAGRAM_SEND_INTERVAL_MS`, default 5000: sustained interval per Instagram account.
    pub send_interval: chrono::Duration,
    /// `INSTAGRAM_SEND_BURST`, default 5: maximum immediate Graph calls.
    pub send_burst: NonZeroU16,
    /// `INSTAGRAM_THROTTLE_BUDGET_SECS`, default 3600: how long a throttled
    /// message keeps backing off before it fails.
    pub throttle_budget: chrono::Duration,
    /// `TOKEN_ENCRYPTION_KEY` (32 hex-encoded bytes), shared with the api.
    pub token_key: dmchat_db::token::TokenKey,
}

impl std::fmt::Debug for WorkerConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorkerConfig")
            .field("database_url", &"***")
            .field("poll_interval", &self.poll_interval)
            .field("send_interval", &self.send_interval)
            .field("send_burst", &self.send_burst)
            .field("throttle_budget", &self.throttle_budget)
            .field("token_key", &"***")
            .finish()
    }
}

impl WorkerConfig {
    pub fn from_env() -> Result<Self> {
        let poll_ms = match optional("WORKER_POLL_INTERVAL_MS") {
            Some(v) => v
                .parse()
                .context("WORKER_POLL_INTERVAL_MS must be a number of milliseconds")?,
            None => 1000,
        };
        let send_interval = match optional("INSTAGRAM_SEND_INTERVAL_MS") {
            Some(value) => chrono::Duration::milliseconds(
                value
                    .parse::<u32>()
                    .ok()
                    .filter(|ms| *ms > 0)
                    .context(
                        "INSTAGRAM_SEND_INTERVAL_MS must be a positive number of milliseconds",
                    )?
                    .into(),
            ),
            None => DEFAULT_SEND_INTERVAL,
        };
        let send_burst = optional("INSTAGRAM_SEND_BURST")
            .map(|value| value.parse::<NonZeroU16>())
            .transpose()
            .context("INSTAGRAM_SEND_BURST must be an integer from 1 to 65535")?
            .unwrap_or(DEFAULT_SEND_BURST);
        let throttle_budget = match optional("INSTAGRAM_THROTTLE_BUDGET_SECS") {
            Some(value) => chrono::Duration::seconds(
                value
                    .parse::<u32>()
                    .ok()
                    .filter(|secs| *secs > 0)
                    .context("INSTAGRAM_THROTTLE_BUDGET_SECS must be a positive number of seconds")?
                    .into(),
            ),
            None => DEFAULT_THROTTLE_BUDGET,
        };
        let mut key = [0; 32];
        hex::decode_to_slice(
            optional("TOKEN_ENCRYPTION_KEY")
                .context("environment variable TOKEN_ENCRYPTION_KEY is required")?,
            &mut key,
        )
        .context("TOKEN_ENCRYPTION_KEY requires 32 hex-encoded bytes")?;
        Ok(Self {
            token_key: dmchat_db::token::TokenKey::new(key),
            database_url: optional("DATABASE_URL")
                .context("environment variable DATABASE_URL is required")?,
            send_interval,
            send_burst,
            throttle_budget,
            poll_interval: Duration::from_millis(poll_ms),
        })
    }
}

fn optional(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}
