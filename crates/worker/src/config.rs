//! Configuration from environment variables (documented in `.env.example`).

use std::time::Duration;

use anyhow::{Context, Result};

#[derive(Clone)]
pub struct WorkerConfig {
    /// `DATABASE_URL`.
    pub database_url: String,
    /// `WORKER_POLL_INTERVAL_MS`, default 1000: pause when the queue is empty.
    pub poll_interval: Duration,
}

impl std::fmt::Debug for WorkerConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorkerConfig")
            .field("database_url", &"***")
            .field("poll_interval", &self.poll_interval)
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
        Ok(Self {
            database_url: optional("DATABASE_URL")
                .context("environment variable DATABASE_URL is required")?,
            poll_interval: Duration::from_millis(poll_ms),
        })
    }
}

fn optional(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}
