//! Held events: comments and taps that started nothing because a safety rule
//! or an inactive automation held them back, and ending a contact's pause.
//!
//! `GET` and `DELETE /api/accounts/{account_id}/held-events` and
//! `POST /api/accounts/{account_id}/contacts/{contact_id}/resume` require a
//! session granting that Account; other Accounts and their contacts answer
//! 404. Resuming only ends the pause: held events are not replayed. Deleting
//! clears the list, except for contacts that are paused.

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use chrono::{DateTime, Utc};
use dmchat_db::{
    activity::{self, Cursor},
    contact,
};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    AppState,
    activity::{PageQuery, encode},
    auth::{authorize, db_error},
};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/accounts/{account_id}/held-events",
            get(list).delete(clear),
        )
        .route(
            "/accounts/{account_id}/contacts/{contact_id}/resume",
            post(resume),
        )
}

#[derive(Serialize, TS)]
#[ts(export, export_to = "../../../web/src/generated/")]
#[serde(rename_all = "snake_case")]
enum HeldEventKind {
    Comment,
    Tap,
}

#[derive(Serialize, TS)]
#[ts(export, export_to = "../../../web/src/generated/")]
struct HeldEvent {
    id: Uuid,
    kind: HeldEventKind,
    contact_id: Uuid,
    /// The contact's Instagram username, when known.
    username: Option<String>,
    /// The comment's text; taps have none.
    text: Option<String>,
    /// Why it was held back, as stored (e.g. `paused`, `max_runs_per_hour`).
    reason: String,
    #[ts(type = "string")]
    received_at: DateTime<Utc>,
    /// Until when the contact is paused; absent when it no longer is.
    #[ts(type = "string | null")]
    paused_until: Option<DateTime<Utc>>,
}

/// One page of the Account's held events, newest first.
#[derive(Serialize, TS)]
#[ts(export, export_to = "../../../web/src/generated/")]
struct HeldEventPage {
    events: Vec<HeldEvent>,
    /// Pass as `cursor` to get the next (older) page; absent on the last one.
    next_cursor: Option<String>,
    /// How many contacts with held events are paused now, on any page.
    #[ts(type = "number")]
    paused_contacts: i64,
}

#[derive(Deserialize)]
struct Filter {
    /// Only events of contacts that are paused now.
    #[serde(default)]
    paused: bool,
}

async fn list(
    State(app): State<AppState>,
    headers: HeaderMap,
    Path(account_id): Path<Uuid>,
    Query(query): Query<PageQuery>,
    Query(filter): Query<Filter>,
) -> Result<Json<HeldEventPage>, StatusCode> {
    let (after, limit) = query.parse()?;
    let mut tx = authorize(&app, &headers, account_id).await?;
    let now = app.clock.now();
    let mut rows = activity::held_events(&mut tx, account_id, after, limit + 1, filter.paused, now)
        .await
        .map_err(db_error)?;
    let paused_contacts = activity::paused_contacts(&mut tx, account_id, now)
        .await
        .map_err(db_error)?;
    tx.commit().await.map_err(db_error)?;
    let next_cursor = if rows.len() as i64 > limit {
        rows.truncate(limit as usize);
        rows.last().map(|e| {
            encode(Cursor {
                created_at: e.received_at,
                id: e.id,
            })
        })
    } else {
        None
    };
    Ok(Json(HeldEventPage {
        events: rows
            .into_iter()
            .map(|e| HeldEvent {
                id: e.id,
                kind: match e.kind.as_str() {
                    "comment" => HeldEventKind::Comment,
                    _ => HeldEventKind::Tap,
                },
                contact_id: e.contact_id,
                username: e.username,
                text: e.text,
                reason: e.hold_reason,
                received_at: e.received_at,
                paused_until: e.paused_until,
            })
            .collect(),
        next_cursor,
        paused_contacts,
    }))
}

/// Clears the held events of contacts that are not paused.
async fn clear(
    State(app): State<AppState>,
    headers: HeaderMap,
    Path(account_id): Path<Uuid>,
) -> Result<StatusCode, StatusCode> {
    let mut tx = authorize(&app, &headers, account_id).await?;
    let cleared = activity::clear_held_events(&mut tx, account_id, app.clock.now())
        .await
        .map_err(db_error)?;
    tx.commit().await.map_err(db_error)?;
    tracing::info!(%account_id, cleared, "held events cleared by the owner");
    Ok(StatusCode::NO_CONTENT)
}

/// Ends the contact's pause; answers 204 also when it was not paused.
async fn resume(
    State(app): State<AppState>,
    headers: HeaderMap,
    Path((account_id, contact_id)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, StatusCode> {
    let mut tx = authorize(&app, &headers, account_id).await?;
    let found = contact::resume(&mut tx, account_id, contact_id)
        .await
        .map_err(db_error)?;
    if !found {
        return Err(StatusCode::NOT_FOUND);
    }
    tx.commit().await.map_err(db_error)?;
    tracing::info!(%account_id, %contact_id, "contact resumed by the owner");
    Ok(StatusCode::NO_CONTENT)
}
