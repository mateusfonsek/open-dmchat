//! DMChat HTTP API.
//!
//! [`router`] builds the whole axum application from an [`AppState`]; the
//! `api` binary serves it and the test harness calls it in-process.

mod auth;
pub mod config;
mod webhook;

use std::sync::Arc;

use axum::{Router, routing::get};
use dmchat_jobs::Clock;
use sqlx::PgPool;

pub use config::{ApiConfig, WebhookConfig};

/// Everything request handlers need.
#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub graph: Arc<dyn dmchat_channel_instagram::graph::GraphApi>,
    pub login: Arc<config::LoginConfig>,
    pub clock: Arc<dyn Clock>,
    pub webhook: Arc<WebhookConfig>,
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .nest("/api", auth::routes())
        .route("/healthz", get(|| async { "ok" }))
        .route(webhook::PATH, get(webhook::verify).post(webhook::ingest))
        .with_state(state)
}
