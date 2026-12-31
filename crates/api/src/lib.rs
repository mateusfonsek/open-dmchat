//! DMChat HTTP API.
//!
//! [`router`] builds the whole axum application from an [`AppState`]; the
//! `api` binary serves it and the test harness calls it in-process.

mod access;
mod activity;
mod auth;
mod automations;
mod browser;
pub mod config;
mod held_events;
mod settings;
mod webhook;

use std::sync::Arc;

use axum::{Router, routing::get};
use dmchat_jobs::Clock;
use sqlx::PgPool;

pub use config::{AccessKey, ApiConfig, WebhookConfig};

/// Everything request handlers need.
#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub graph: Arc<dyn dmchat_channel_instagram::graph::GraphApi>,
    pub login: Arc<config::LoginConfig>,
    pub clock: Arc<dyn Clock>,
    pub webhook: Arc<WebhookConfig>,
    /// `None` when the installation is open to anyone.
    pub access_key: Option<AccessKey>,
}

/// Upserts the shipped templates into the catalogue (ADR-0010). Run at
/// startup, after migrations.
pub async fn seed_templates(pool: &PgPool) -> sqlx::Result<()> {
    let templates: Vec<_> = dmchat_flow_engine::catalog::FILES
        .iter()
        .map(|(id, version, json)| {
            let definition =
                serde_json::from_str(json).expect("catalogue templates are valid JSON");
            (id.to_string(), *version, definition)
        })
        .collect();
    dmchat_db::template::seed(pool, &templates).await
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .nest("/api", auth::routes(&state))
        .route("/healthz", get(|| async { "ok" }))
        .route(webhook::PATH, get(webhook::verify).post(webhook::ingest))
        .with_state(state)
}
