//! Same-origin UI endpoints. Only the opaque session id crosses the cookie boundary.
use crate::{AppState, access};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{HeaderMap, StatusCode, header},
    middleware::from_fn_with_state,
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use chrono::Duration;
use dmchat_channel_instagram::login;
use dmchat_db::{account, session};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use ts_rs::TS;
use uuid::Uuid;

/// How long a session lasts without being used.
const SESSION: Duration = Duration::days(30);
/// A session is renewed on use, at most this often.
const RENEWAL: Duration = Duration::days(1);
const STATE: Duration = Duration::minutes(10);

pub fn routes(app: &AppState) -> Router<AppState> {
    let pages = Router::new()
        .route("/auth/start", get(start))
        .route("/auth/callback", get(callback))
        .route_layer(from_fn_with_state(app.clone(), access::gate_page));
    let data = Router::new()
        .merge(crate::automations::routes())
        .merge(crate::settings::routes())
        .merge(crate::activity::routes())
        .merge(crate::held_events::routes())
        .route("/accounts", get(accounts))
        .route("/accounts/{id}", get(detail))
        .route_layer(from_fn_with_state(app.clone(), access::gate));
    // Only these two answer without the access key.
    let open = Router::new()
        .route(
            "/access",
            post(access::enter).layer(DefaultBodyLimit::max(access::MAX_BODY)),
        )
        .route("/auth/logout", post(logout));
    Router::new()
        .merge(pages)
        .merge(data)
        .merge(open)
        .layer(axum::middleware::map_response(
            |mut res: Response| async move {
                res.headers_mut().insert(
                    header::CACHE_CONTROL,
                    header::HeaderValue::from_static("no-store"),
                );
                res.headers_mut().insert(
                    header::REFERRER_POLICY,
                    header::HeaderValue::from_static("no-referrer"),
                );
                res
            },
        ))
}

pub(crate) fn cookie(headers: &HeaderMap, name: &str) -> Option<Uuid> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|h| h.to_str().ok())
        .flat_map(|h| h.split(';'))
        .filter_map(|part| part.trim().split_once('='))
        .find(|(key, _)| *key == name)?
        .1
        .parse()
        .ok()
}

pub(crate) fn set_cookie(
    app: &AppState,
    res: &mut Response,
    name: &str,
    value: Uuid,
    ttl: Duration,
) {
    let secure = if app.login.secure { "; Secure" } else { "" };
    let value = format!(
        "{name}={value}; Path=/; HttpOnly; SameSite=Lax; Max-Age={}{secure}",
        ttl.num_seconds()
    );
    res.headers_mut()
        .append(header::SET_COOKIE, value.parse().expect("cookie with UUID"));
}

fn signature(app: &AppState, nonce: Uuid, expires: i64) -> Hmac<Sha256> {
    let mut mac =
        Hmac::new_from_slice(app.webhook.app_secret.expose().as_bytes()).expect("HMAC key");
    mac.update(b"dmchat:oauth:");
    mac.update(nonce.as_bytes());
    mac.update(&expires.to_be_bytes());
    mac
}

async fn start(State(app): State<AppState>) -> Response {
    let nonce = Uuid::new_v4();
    let expires = (app.clock.now() + STATE).timestamp();
    let tag = signature(&app, nonce, expires).finalize().into_bytes();
    let state = format!("{expires}.{}", hex::encode(tag));
    let url = login::authorize(
        &app.login.app_id,
        &app.login.config_id,
        &app.login.callback,
        &state,
    );
    let mut res = Redirect::to(url.as_str()).into_response();
    set_cookie(&app, &mut res, "oauth", nonce, STATE);
    res
}

#[derive(Deserialize)]
struct Callback {
    code: Option<String>,
    state: Option<String>,
}

fn verify(app: &AppState, headers: &HeaderMap, query: &Callback) -> Option<()> {
    let nonce = cookie(headers, "oauth")?;
    let (time, tag) = query.state.as_ref()?.split_once('.')?;
    let expires = time.parse().ok()?;
    if app.clock.now().timestamp() >= expires {
        return None;
    }
    signature(app, nonce, expires)
        .verify_slice(&hex::decode(tag).ok()?)
        .ok()
}

async fn callback(
    State(app): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<Callback>,
) -> Result<Response, StatusCode> {
    verify(&app, &headers, &query).ok_or(StatusCode::BAD_REQUEST)?;
    let mut res = match query.code.filter(|c| !c.is_empty()) {
        Some(code) => match finish(&app, &code, cookie(&headers, "session")).await {
            Ok(id) => {
                let mut res = Redirect::to("/").into_response();
                set_cookie(&app, &mut res, "session", id, SESSION);
                res
            }
            Err(()) => Redirect::to("/?signin=failed").into_response(),
        },
        None => Redirect::to("/?signin=failed").into_response(),
    };
    set_cookie(&app, &mut res, "oauth", Uuid::nil(), Duration::zero());
    Ok(res)
}

async fn finish(app: &AppState, code: &str, previous: Option<Uuid>) -> Result<Uuid, ()> {
    let grant = login::sign_in(
        app.graph.as_ref(),
        &app.login.app_id,
        app.webhook.app_secret.expose(),
        &app.login.callback,
        code,
    )
    .await
    .map_err(|error| tracing::warn!(%error,"Graph sign-in failed"))?;
    let encrypted = app
        .login
        .key
        .encrypt(&grant.business, &grant.token)
        .map_err(|_| tracing::error!("token encryption failed"))?;
    let shared: Vec<_> = grant
        .accounts
        .into_iter()
        .map(|a| session::SharedAccount {
            external_id: a.id,
            username: a.username,
            picture: a.picture,
        })
        .collect();
    let now = app.clock.now();
    session::sign_in(
        &app.pool,
        &grant.business,
        &encrypted,
        &shared,
        now,
        now + SESSION,
        previous,
    )
    .await
    .map_err(|_| tracing::error!("could not save sign-in"))
}

/// Ends the sign-in and locks the installation again. Needs no access key, so
/// that it always works.
async fn logout(State(app): State<AppState>, headers: HeaderMap) -> Result<Response, StatusCode> {
    if let Some(id) = cookie(&headers, "session") {
        session::sign_out(&app.pool, id).await.map_err(db_error)?;
    }
    access::lock(&app, &headers).await?;
    let mut res = StatusCode::NO_CONTENT.into_response();
    for name in ["session", access::COOKIE] {
        set_cookie(&app, &mut res, name, Uuid::nil(), Duration::zero());
    }
    Ok(res)
}

pub(crate) fn db_error(error: sqlx::Error) -> StatusCode {
    tracing::error!(%error, "database error");
    StatusCode::INTERNAL_SERVER_ERROR
}

/// Checks that the session cookie grants `account_id` and returns the
/// Account's scoped transaction, in which the grant stays valid (the channel
/// account cannot be reassigned until it ends). 401 without a valid session,
/// 404 when the Account is not granted (its existence is not revealed).
/// Commit it before calling Meta.
pub(crate) async fn authorize(
    app: &AppState,
    headers: &HeaderMap,
    account_id: Uuid,
) -> Result<sqlx::Transaction<'static, sqlx::Postgres>, StatusCode> {
    let id = cookie(headers, "session").ok_or(StatusCode::UNAUTHORIZED)?;
    match session::authorize(&app.pool, id, account_id, app.clock.now())
        .await
        .map_err(db_error)?
    {
        session::Access::Granted(tx) => Ok(tx),
        session::Access::NotGranted => Err(StatusCode::NOT_FOUND),
        session::Access::NoSession => Err(StatusCode::UNAUTHORIZED),
    }
}

async fn grants(app: &AppState, headers: &HeaderMap) -> Result<Vec<Uuid>, StatusCode> {
    let id = cookie(headers, "session").ok_or(StatusCode::UNAUTHORIZED)?;
    session::grants(&app.pool, id, app.clock.now())
        .await
        .map_err(db_error)?
        .ok_or(StatusCode::UNAUTHORIZED)
}

#[derive(Serialize, TS)]
#[ts(export, export_to = "../../../web/src/generated/")]
struct Account {
    id: Uuid,
    username: String,
    picture: Option<String>,
    disconnected: bool,
}

async fn load(app: &AppState, id: Uuid) -> Result<Account, StatusCode> {
    let a = account::summary(&app.pool, id).await.map_err(db_error)?;
    Ok(Account {
        id: a.id,
        username: a.username,
        picture: a.picture,
        disconnected: a.disconnected,
    })
}

/// The session's Accounts. The web app asks for them whenever it is opened or
/// focused, so this is also where a session in use is renewed.
async fn accounts(State(app): State<AppState>, headers: HeaderMap) -> Result<Response, StatusCode> {
    let mut result = Vec::new();
    for id in grants(&app, &headers).await? {
        result.push(load(&app, id).await?);
    }
    let mut res = Json(result).into_response();
    if let Some(id) = cookie(&headers, "session") {
        let now = app.clock.now();
        let expires = now + SESSION;
        if session::renew(&app.pool, id, now, expires - RENEWAL, expires)
            .await
            .map_err(db_error)?
        {
            set_cookie(&app, &mut res, "session", id, SESSION);
        }
    }
    Ok(res)
}

async fn detail(
    State(app): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<Json<Account>, StatusCode> {
    if !grants(&app, &headers).await?.contains(&id) {
        return Err(StatusCode::NOT_FOUND);
    }
    Ok(Json(load(&app, id).await?))
}
