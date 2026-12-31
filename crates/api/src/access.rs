//! The installation's access key, asked for before anything else (ADR-0016).
//!
//! It opens a server and identifies nobody. [`gate`] refuses every `/api`
//! request of a browser that has not entered it.

use axum::{
    Json,
    extract::{Request, State},
    http::{HeaderMap, StatusCode},
    middleware::Next,
    response::{IntoResponse, Redirect, Response},
};
use chrono::Duration;
use dmchat_db::access;
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    AppState,
    auth::{cookie, db_error, set_cookie},
    config::AccessKey,
};

pub const COOKIE: &str = "access";
/// How long a browser remembers the key. Not renewed.
const ACCESS: Duration = Duration::days(30);
/// Largest body [`enter`] reads: it answers strangers.
pub const MAX_BODY: usize = 4 * 1024;

/// Keyed by the access key, so changing the key ends every access session,
/// and the stored digest is of no use to whoever reads a backup.
fn digest(key: &AccessKey, id: Uuid) -> Vec<u8> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key.expose().as_bytes()).expect("HMAC key");
    mac.update(b"dmchat:access:");
    mac.update(id.as_bytes());
    mac.finalize().into_bytes().to_vec()
}

#[derive(Serialize, TS)]
#[ts(export, export_to = "../../../web/src/generated/")]
#[serde(rename_all = "snake_case")]
enum LockedCode {
    AccessKeyRequired,
}

/// Body of the 401 that asks for the access key. A missing sign-in answers
/// 401 without it.
#[derive(Serialize, TS)]
#[ts(export, export_to = "../../../web/src/generated/")]
struct Locked {
    code: LockedCode,
}

/// Whether the request may go on: the key is off, or this browser entered it.
async fn is_open(app: &AppState, headers: &HeaderMap) -> Result<bool, StatusCode> {
    let Some(key) = &app.access_key else {
        return Ok(true);
    };
    let Some(id) = cookie(headers, COOKIE) else {
        return Ok(false);
    };
    access::is_open(&app.pool, &digest(key, id), app.clock.now())
        .await
        .map_err(db_error)
}

/// Middleware of every route but entering the key and signing out.
pub async fn gate(
    State(app): State<AppState>,
    request: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    if is_open(&app, request.headers()).await? {
        return Ok(next.run(request).await);
    }
    Ok((
        StatusCode::UNAUTHORIZED,
        Json(Locked {
            code: LockedCode::AccessKeyRequired,
        }),
    )
        .into_response())
}

/// [`gate`] for the addresses a browser navigates to during sign-in: they
/// lead to the key's screen instead of a bare error.
pub async fn gate_page(
    State(app): State<AppState>,
    request: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    if is_open(&app, request.headers()).await? {
        return Ok(next.run(request).await);
    }
    Ok(Redirect::to("/").into_response())
}

#[derive(Deserialize, TS)]
#[ts(export, export_to = "../../../web/src/generated/")]
pub struct EnterAccessKey {
    key: String,
}

/// Exchanges the access key for an access session. 401 when it is wrong, 404
/// when this installation has none. Attempts are not limited: the key is too
/// long to guess, and a limit could lock the owner out.
pub async fn enter(
    State(app): State<AppState>,
    Json(body): Json<EnterAccessKey>,
) -> Result<Response, StatusCode> {
    let key = app.access_key.as_ref().ok_or(StatusCode::NOT_FOUND)?;
    // Digests have one length, so the comparison does not reveal the key's.
    let given = Sha256::digest(body.key.trim());
    let expected = Sha256::digest(key.expose());
    if !bool::from(given.as_slice().ct_eq(expected.as_slice())) {
        tracing::warn!("rejected a wrong access key");
        return Err(StatusCode::UNAUTHORIZED);
    }
    let id = Uuid::new_v4();
    let now = app.clock.now();
    access::open(&app.pool, &digest(key, id), now, now + ACCESS)
        .await
        .map_err(db_error)?;
    let mut res = StatusCode::NO_CONTENT.into_response();
    set_cookie(&app, &mut res, COOKIE, id, ACCESS);
    Ok(res)
}

/// Ends this browser's access session, if there is one.
pub async fn lock(app: &AppState, headers: &HeaderMap) -> Result<(), StatusCode> {
    if let (Some(key), Some(id)) = (&app.access_key, cookie(headers, COOKIE)) {
        access::close(&app.pool, &digest(key, id))
            .await
            .map_err(db_error)?;
    }
    Ok(())
}
