//! Meta webhook endpoint (ADR-0009): verify, store, enqueue, answer 200.

use std::collections::{BTreeSet, HashMap};

use axum::{
    body::Bytes,
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use dmchat_channel_instagram::{signature, webhook};
use dmchat_channel_sdk::ChannelKind;
use dmchat_jobs::{NewJob, kind};
use serde_json::{Value, json};
use subtle::ConstantTimeEq;

use crate::AppState;

pub const PATH: &str = "/webhooks/instagram";

/// Verification handshake: echoes `hub.challenge` when `hub.verify_token`
/// matches `WEBHOOK_VERIFY_TOKEN`, answers 403 otherwise.
pub async fn verify(
    State(state): State<AppState>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let mode = params.get("hub.mode").map(String::as_str);
    let token = params
        .get("hub.verify_token")
        .map(String::as_bytes)
        .unwrap_or_default();
    let expected = state.webhook.verify_token.expose().as_bytes();
    let token_ok: bool = token.ct_eq(expected).into();
    match (mode, params.get("hub.challenge")) {
        (Some("subscribe"), Some(challenge)) if token_ok => {
            (StatusCode::OK, challenge.clone()).into_response()
        }
        _ => StatusCode::FORBIDDEN.into_response(),
    }
}

/// Delivery: 401 unless `X-Hub-Signature-256` signs the raw body; otherwise
/// stores a raw event, enqueues its processing and answers 200.
pub async fn ingest(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> Response {
    let header = headers
        .get(signature::SIGNATURE_HEADER)
        .and_then(|v| v.to_str().ok());
    if !signature::verify(state.webhook.app_secret.expose().as_bytes(), &body, header) {
        tracing::warn!("rejected webhook delivery with a missing or invalid signature");
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let Ok(payload) = serde_json::from_slice::<Value>(&body) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    match store(&state, &payload).await {
        Ok(raw_event_id) => {
            tracing::debug!(raw_event_id, "stored webhook delivery");
            StatusCode::OK.into_response()
        }
        Err(error) => {
            // Meta retries non-2xx deliveries.
            tracing::error!(%error, "failed to store webhook delivery");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

async fn store(state: &AppState, payload: &Value) -> sqlx::Result<i64> {
    let now = state.clock.now();
    let mut tx = state.pool.begin().await?;
    // Acquire enqueue locks in a stable order even for reversed batches.
    // Leave routing and event parsing to the worker.
    let mut destinations: BTreeSet<_> = webhook::entries(payload)
        .unwrap_or_default()
        .into_iter()
        .flatten()
        .map(|entry| Some(entry.channel_account_id))
        .collect();
    if destinations.is_empty() {
        destinations.insert(None);
    }
    let raw_event_id = dmchat_db::raw_event::insert(
        &mut *tx,
        ChannelKind::Instagram.as_str(),
        payload,
        now,
        destinations.len() as i32,
    )
    .await?;
    for destination in destinations {
        let mut job = NewJob::system(
            kind::PROCESS_RAW_EVENT,
            json!({ "raw_event_id": raw_event_id, "destination": destination }),
            now,
        );
        if let Some(id) = destination {
            job = job.partition(format!("inbound:instagram:{id}"));
        }
        dmchat_jobs::enqueue(&mut tx, job, now).await?;
    }
    tx.commit().await?;
    Ok(raw_event_id)
}
