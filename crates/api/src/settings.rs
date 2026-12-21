//! Account settings: how long a human reply pauses a contact, and the loop
//! guards (ADR-0012).
//!
//! `GET`/`PUT /api/accounts/{account_id}/settings` require a session
//! granting that Account; other Accounts answer 404.

use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
};
use dmchat_db::account::{self, Settings};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    AppState,
    auth::{authorize, db_error},
};

pub fn routes() -> Router<AppState> {
    Router::new().route("/accounts/{account_id}/settings", get(read).put(update))
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../web/src/generated/")]
struct AccountSettings {
    /// How long a human reply pauses automations for the contact (1–720).
    human_reply_pause_hours: i32,
    /// Loop guard: steps one run may execute (1–1000).
    max_steps_per_run: i32,
    /// Loop guard: runs one contact may start per hour (1–1000).
    max_runs_per_contact_per_hour: i32,
}

impl From<Settings> for AccountSettings {
    fn from(s: Settings) -> Self {
        Self {
            human_reply_pause_hours: s.human_reply_pause_hours,
            max_steps_per_run: s.max_steps_per_run,
            max_runs_per_contact_per_hour: s.max_runs_per_contact_per_hour,
        }
    }
}

/// A setting outside its allowed range.
#[derive(Debug, Serialize, TS)]
#[ts(export, export_to = "../../../web/src/generated/")]
struct SettingError {
    field: String,
    min: i32,
    max: i32,
}

#[derive(Debug, Serialize, TS)]
#[ts(export, export_to = "../../../web/src/generated/")]
struct SettingErrors {
    errors: Vec<SettingError>,
}

async fn read(
    State(app): State<AppState>,
    headers: HeaderMap,
    Path(account_id): Path<Uuid>,
) -> Result<Json<AccountSettings>, StatusCode> {
    let mut tx = authorize(&app, &headers, account_id).await?;
    let settings = account::settings(&mut tx, account_id)
        .await
        .map_err(db_error)?
        .ok_or(StatusCode::NOT_FOUND)?;
    tx.commit().await.map_err(db_error)?;
    Ok(Json(settings.into()))
}

async fn update(
    State(app): State<AppState>,
    headers: HeaderMap,
    Path(account_id): Path<Uuid>,
    Json(body): Json<AccountSettings>,
) -> Result<Response, StatusCode> {
    let mut tx = authorize(&app, &headers, account_id).await?;
    let mut errors = Vec::new();
    for (field, value, range) in [
        (
            "human_reply_pause_hours",
            body.human_reply_pause_hours,
            Settings::PAUSE_HOURS,
        ),
        ("max_steps_per_run", body.max_steps_per_run, Settings::GUARD),
        (
            "max_runs_per_contact_per_hour",
            body.max_runs_per_contact_per_hour,
            Settings::GUARD,
        ),
    ] {
        if !range.contains(&value) {
            errors.push(SettingError {
                field: field.into(),
                min: *range.start(),
                max: *range.end(),
            });
        }
    }
    if !errors.is_empty() {
        return Ok((
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(SettingErrors { errors }),
        )
            .into_response());
    }
    let saved = account::update_settings(
        &mut tx,
        account_id,
        Settings {
            human_reply_pause_hours: body.human_reply_pause_hours,
            max_steps_per_run: body.max_steps_per_run,
            max_runs_per_contact_per_hour: body.max_runs_per_contact_per_hour,
        },
    )
    .await
    .map_err(db_error)?
    .ok_or(StatusCode::NOT_FOUND)?;
    tx.commit().await.map_err(db_error)?;
    Ok(Json(AccountSettings::from(saved)).into_response())
}
