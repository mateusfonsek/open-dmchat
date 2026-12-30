//! Quick Automations of an Account: recent posts for the picker, create from
//! a template, save the form (draft), Activate (publish), deactivate,
//! reactivate and delete.
//!
//! Every route is under `/api/accounts/{account_id}` and requires a session
//! granting that Account; other Accounts' automations answer 404.

use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use dmchat_channel_instagram::media;
use dmchat_content::Unit;
use dmchat_core::trigger::PostScope;
use dmchat_db::automation::{self, CommentTriggerRow, NewAutomation};
use dmchat_flow_engine::template::{self, AnswerError, Answers, Part, Problem, Template};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    AppState,
    auth::{authorize, db_error},
};

/// Posts offered by the picker.
const RECENT_MEDIA: u32 = 25;

/// Longest automation name, in characters; the table enforces it too.
const MAX_NAME_CHARS: usize = 80;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/accounts/{account_id}/media", get(recent_media))
        .route("/accounts/{account_id}/automations", get(list).post(create))
        .route(
            "/accounts/{account_id}/automations/{id}",
            get(detail).put(save).patch(rename).delete(remove),
        )
        .route(
            "/accounts/{account_id}/automations/{id}/activate",
            post(activate),
        )
        .route(
            "/accounts/{account_id}/automations/{id}/deactivate",
            post(deactivate),
        )
        .route(
            "/accounts/{account_id}/automations/{id}/reactivate",
            post(reactivate),
        )
}

#[derive(Serialize, TS)]
#[ts(export, export_to = "../../../web/src/generated/")]
struct MediaItem {
    id: String,
    caption: Option<String>,
    media_type: Option<String>,
    media_product_type: Option<String>,
    thumbnail_url: Option<String>,
    media_url: Option<String>,
    permalink: Option<String>,
    timestamp: Option<String>,
}

async fn recent_media(
    State(app): State<AppState>,
    headers: HeaderMap,
    Path(account_id): Path<Uuid>,
) -> Result<Json<Vec<MediaItem>>, StatusCode> {
    let mut tx = authorize(&app, &headers, account_id).await?;
    let credentials = dmchat_db::account::credentials(&mut tx, account_id)
        .await
        .map_err(db_error)?
        .ok_or(StatusCode::NOT_FOUND)?;
    tx.commit().await.map_err(db_error)?;
    if credentials.disconnected {
        return Err(StatusCode::CONFLICT);
    }
    let token = app
        .login
        .key
        .decrypt(&credentials.business, &credentials.encrypted_token)
        .map_err(|_| {
            tracing::error!("cannot decrypt a Business connection token");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
    let posts = media::recent(
        app.graph.as_ref(),
        &token,
        &credentials.external_id,
        RECENT_MEDIA,
    )
    .await
    .map_err(|error| {
        tracing::warn!(%error, "listing media failed");
        StatusCode::BAD_GATEWAY
    })?;
    Ok(Json(
        posts
            .into_iter()
            .map(|m| MediaItem {
                id: m.id,
                caption: m.caption,
                media_type: m.media_type,
                media_product_type: m.media_product_type,
                thumbnail_url: m.thumbnail_url,
                media_url: m.media_url,
                permalink: m.permalink,
                timestamp: m.timestamp,
            })
            .collect(),
    ))
}

#[derive(Serialize, TS)]
#[ts(export, export_to = "../../../web/src/generated/")]
#[serde(rename_all = "snake_case")]
enum AutomationStatus {
    Draft,
    Active,
    Inactive,
}

#[derive(Serialize, TS)]
#[ts(export, export_to = "../../../web/src/generated/")]
#[serde(rename_all = "snake_case")]
enum PostScopeKind {
    Specific,
    Any,
}

#[derive(Serialize, TS)]
#[ts(export, export_to = "../../../web/src/generated/")]
struct Automation {
    id: Uuid,
    /// The owner's label for it, if named.
    name: Option<String>,
    status: AutomationStatus,
    template_id: String,
    template_version: i32,
    #[ts(type = "Record<string, boolean>")]
    toggles: Value,
    #[ts(type = "Record<string, unknown>")]
    answers: Value,
    /// Number of the live flow version, once activated.
    live_version: Option<i32>,
    /// The saved form differs from what is live (or nothing is live yet).
    has_unpublished_changes: bool,
    /// Post scope of the published trigger (what actually matches), once
    /// activated; the draft's may differ.
    live_post_scope: Option<PostScopeKind>,
    /// The published trigger's post when its scope is `specific`.
    live_media_id: Option<String>,
    /// The form was saved at least once, so it can be activated.
    draft_saved: bool,
    /// Incremented by every save; Activate names the revision it publishes.
    revision: i32,
    #[ts(type = "string")]
    created_at: chrono::DateTime<chrono::Utc>,
}

impl From<automation::Automation> for Automation {
    fn from(a: automation::Automation) -> Self {
        Self {
            id: a.id,
            name: a.name,
            status: match a.status.as_str() {
                "active" => AutomationStatus::Active,
                "inactive" => AutomationStatus::Inactive,
                _ => AutomationStatus::Draft,
            },
            template_id: a.template_id,
            template_version: a.template_version,
            toggles: a.toggles,
            answers: a.answers,
            live_version: a.live_version,
            has_unpublished_changes: a.has_unpublished_changes,
            live_post_scope: a.live_post_scope.as_deref().map(|scope| match scope {
                "any" => PostScopeKind::Any,
                _ => PostScopeKind::Specific,
            }),
            live_media_id: a.live_media_id,
            draft_saved: a.draft_flow.is_some(),
            revision: a.revision,
            created_at: a.created_at,
        }
    }
}

/// A problem with one form field, for the form to show next to it.
#[derive(Debug, Serialize, TS)]
#[ts(export, export_to = "../../../web/src/generated/")]
struct FieldError {
    /// Answer or toggle name.
    field: String,
    /// Item of a list answer (a keyword, a button).
    index: Option<u32>,
    /// Part of that item.
    part: Option<FieldPart>,
    code: ErrorCode,
    /// The limit that was exceeded or not reached.
    limit: Option<u32>,
    unit: Option<LimitUnit>,
}

#[derive(Debug, Serialize, TS)]
#[ts(export, export_to = "../../../web/src/generated/")]
#[serde(rename_all = "snake_case")]
enum FieldPart {
    Title,
    Url,
}

#[derive(Debug, Serialize, TS)]
#[ts(export, export_to = "../../../web/src/generated/")]
#[serde(rename_all = "snake_case")]
enum ErrorCode {
    Required,
    Invalid,
    TooLong,
    TooFew,
    TooMany,
    InvalidUrl,
    UnknownToggle,
    UnknownAnswer,
    KeywordConflict,
    Requires,
}

#[derive(Debug, Serialize, TS)]
#[ts(export, export_to = "../../../web/src/generated/")]
#[serde(rename_all = "snake_case")]
enum LimitUnit {
    Bytes,
    Chars,
}

impl From<AnswerError> for FieldError {
    fn from(e: AnswerError) -> Self {
        let n = |v: usize| Some(u32::try_from(v).unwrap_or(u32::MAX));
        let (code, limit, unit) = match e.problem {
            Problem::Required => (ErrorCode::Required, None, None),
            Problem::Invalid => (ErrorCode::Invalid, None, None),
            Problem::TooLong { max, unit } => (
                ErrorCode::TooLong,
                n(max),
                Some(match unit {
                    Unit::Bytes => LimitUnit::Bytes,
                    Unit::Chars => LimitUnit::Chars,
                }),
            ),
            Problem::TooFew { min } => (ErrorCode::TooFew, n(min), None),
            Problem::TooMany { max } => (ErrorCode::TooMany, n(max), None),
            Problem::InvalidUrl => (ErrorCode::InvalidUrl, None, None),
            Problem::UnknownAnswer => (ErrorCode::UnknownAnswer, None, None),
            Problem::KeywordConflict => (ErrorCode::KeywordConflict, None, None),
            Problem::UnknownToggle => (ErrorCode::UnknownToggle, None, None),
            Problem::Requires => (ErrorCode::Requires, None, None),
        };
        Self {
            field: e.field,
            index: e.index.and_then(n),
            part: e.part.map(|p| match p {
                Part::Title => FieldPart::Title,
                Part::Url => FieldPart::Url,
            }),
            code,
            limit,
            unit,
        }
    }
}

#[derive(Serialize, TS)]
#[ts(export, export_to = "../../../web/src/generated/")]
struct ValidationErrors {
    errors: Vec<FieldError>,
}

fn invalid(errors: Vec<AnswerError>) -> Response {
    (
        StatusCode::UNPROCESSABLE_ENTITY,
        Json(ValidationErrors {
            errors: errors.into_iter().map(FieldError::from).collect(),
        }),
    )
        .into_response()
}

async fn list(
    State(app): State<AppState>,
    headers: HeaderMap,
    Path(account_id): Path<Uuid>,
) -> Result<Json<Vec<Automation>>, StatusCode> {
    let mut tx = authorize(&app, &headers, account_id).await?;
    let rows = automation::list(&mut tx, account_id)
        .await
        .map_err(db_error)?;
    tx.commit().await.map_err(db_error)?;
    Ok(Json(rows.into_iter().map(Automation::from).collect()))
}

#[derive(Deserialize, TS)]
#[ts(export, export_to = "../../../web/src/generated/")]
struct CreateAutomation {
    template_id: String,
    /// Language of the default texts (`en` or `pt-BR`; others fall back to English).
    language: String,
}

async fn create(
    State(app): State<AppState>,
    headers: HeaderMap,
    Path(account_id): Path<Uuid>,
    Json(body): Json<Value>,
) -> Result<(StatusCode, Json<Automation>), StatusCode> {
    let mut tx = authorize(&app, &headers, account_id).await?;
    // Checked after authorization, so a foreign Account is still not found.
    if template::contains_nul(&body) {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }
    let body: CreateAutomation =
        serde_json::from_value(body).map_err(|_| StatusCode::UNPROCESSABLE_ENTITY)?;
    let (version, definition) = dmchat_db::template::latest(&mut *tx, &body.template_id)
        .await
        .map_err(db_error)?
        .ok_or(StatusCode::UNPROCESSABLE_ENTITY)?;
    let template = parse_template(definition)?;
    let toggles = serde_json::to_value(template.default_toggles()).expect("toggles serialise");
    let answers = Value::Object(template.default_answers(&body.language));
    let id = automation::create(
        &mut tx,
        account_id,
        NewAutomation {
            template_id: &template.id,
            template_version: version,
            toggles: &toggles,
            answers: &answers,
        },
        app.clock.now(),
    )
    .await
    .map_err(db_error)?;
    let created = automation::find(&mut tx, account_id, id)
        .await
        .map_err(db_error)?
        .ok_or(StatusCode::INTERNAL_SERVER_ERROR)?;
    tx.commit().await.map_err(db_error)?;
    Ok((StatusCode::CREATED, Json(created.into())))
}

fn parse_template(definition: Value) -> Result<Template, StatusCode> {
    serde_json::from_value(definition).map_err(|error| {
        tracing::error!(%error, "stored template is invalid");
        StatusCode::INTERNAL_SERVER_ERROR
    })
}

async fn detail(
    State(app): State<AppState>,
    headers: HeaderMap,
    Path((account_id, id)): Path<(Uuid, Uuid)>,
) -> Result<Json<Automation>, StatusCode> {
    let mut tx = authorize(&app, &headers, account_id).await?;
    let found = automation::find(&mut tx, account_id, id)
        .await
        .map_err(db_error)?
        .ok_or(StatusCode::NOT_FOUND)?;
    tx.commit().await.map_err(db_error)?;
    Ok(Json(found.into()))
}

#[derive(Deserialize, TS)]
#[ts(export, export_to = "../../../web/src/generated/")]
struct SaveAutomation {
    #[ts(type = "Record<string, boolean>")]
    toggles: serde_json::Map<String, Value>,
    #[ts(type = "Record<string, unknown>")]
    answers: Answers,
}

/// Renders the form into a flow and a trigger, or every problem with it.
fn compile(
    template: &Template,
    toggles: &serde_json::Map<String, Value>,
    answers: &Answers,
) -> Result<(Value, CommentTriggerRow), Vec<AnswerError>> {
    let toggles = template.validate_form(toggles, answers)?;
    let trigger = template.comment_trigger(answers);
    let flow = template::render(template, &toggles, answers);
    match (trigger, flow) {
        (Ok(trigger), Ok(flow)) => {
            let (post_scope, media_id) = match trigger.post_scope {
                PostScope::Specific { media_id } => ("specific", Some(media_id)),
                PostScope::Any => ("any", None),
            };
            Ok((
                serde_json::to_value(flow).expect("flows serialise"),
                CommentTriggerRow {
                    id: Uuid::nil(),
                    automation_id: Uuid::nil(),
                    // Assigned by `publish`.
                    flow_version_id: Uuid::nil(),
                    post_scope: post_scope.into(),
                    media_id,
                    keywords: trigger.keywords,
                    exclude_keywords: trigger.exclude_keywords,
                    include_replies: trigger.include_replies,
                },
            ))
        }
        (trigger, flow) => Err(trigger
            .err()
            .into_iter()
            .chain(flow.err())
            .flatten()
            .collect()),
    }
}

async fn load_template(
    tx: &mut sqlx::PgConnection,
    found: &automation::Automation,
) -> Result<Template, StatusCode> {
    let definition =
        dmchat_db::template::find(&mut *tx, &found.template_id, found.template_version)
            .await
            .map_err(db_error)?
            .ok_or(StatusCode::INTERNAL_SERVER_ERROR)?;
    parse_template(definition)
}

/// Saves the form as the draft. Never changes what is live (ADR-0005: the
/// draft flow is re-rendered from the template on every save).
async fn save(
    State(app): State<AppState>,
    headers: HeaderMap,
    Path((account_id, id)): Path<(Uuid, Uuid)>,
    Json(body): Json<SaveAutomation>,
) -> Result<Response, StatusCode> {
    let mut tx = authorize(&app, &headers, account_id).await?;
    let found = automation::find_for_update(&mut tx, account_id, id)
        .await
        .map_err(db_error)?
        .ok_or(StatusCode::NOT_FOUND)?;
    let template = load_template(&mut tx, &found).await?;
    let (flow, _) = match compile(&template, &body.toggles, &body.answers) {
        Ok(compiled) => compiled,
        Err(errors) => return Ok(invalid(errors)),
    };
    let toggles = Value::Object(body.toggles);
    let answers = Value::Object(body.answers);
    automation::save_draft(
        &mut tx,
        account_id,
        id,
        &toggles,
        &answers,
        &flow,
        app.clock.now(),
    )
    .await
    .map_err(db_error)?;
    let saved = automation::find(&mut tx, account_id, id)
        .await
        .map_err(db_error)?
        .ok_or(StatusCode::NOT_FOUND)?;
    tx.commit().await.map_err(db_error)?;
    Ok(Json(Automation::from(saved)).into_response())
}

#[derive(Deserialize, TS)]
#[ts(export, export_to = "../../../web/src/generated/")]
struct RenameAutomation {
    /// Blank clears the name.
    name: String,
}

/// Names an automation. The name is a label outside the form, so it applies
/// at once: nothing to publish, and the form may still be incomplete.
async fn rename(
    State(app): State<AppState>,
    headers: HeaderMap,
    Path((account_id, id)): Path<(Uuid, Uuid)>,
    Json(body): Json<RenameAutomation>,
) -> Result<Json<Automation>, StatusCode> {
    let mut tx = authorize(&app, &headers, account_id).await?;
    let name = Some(body.name.trim()).filter(|n| !n.is_empty());
    if name.is_some_and(|n| n.chars().count() > MAX_NAME_CHARS || n.contains(char::is_control)) {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }
    automation::rename(&mut tx, account_id, id, name, app.clock.now())
        .await
        .map_err(db_error)?;
    let renamed = automation::find(&mut tx, account_id, id)
        .await
        .map_err(db_error)?
        .ok_or(StatusCode::NOT_FOUND)?;
    tx.commit().await.map_err(db_error)?;
    Ok(Json(renamed.into()))
}

/// Publishes the saved form: a new flow version becomes live together with
/// its trigger. For a Quick Automation the first publish is called Activate.
#[derive(Deserialize, TS)]
#[ts(export, export_to = "../../../web/src/generated/")]
struct ActivateAutomation {
    /// The revision the owner saved and wants live; another save since then
    /// answers 409.
    revision: i32,
}

async fn activate(
    State(app): State<AppState>,
    headers: HeaderMap,
    Path((account_id, id)): Path<(Uuid, Uuid)>,
    Json(body): Json<ActivateAutomation>,
) -> Result<Response, StatusCode> {
    let mut tx = authorize(&app, &headers, account_id).await?;
    // Locked before reading: the draft compiled here is the one frozen below.
    let found = automation::find_for_update(&mut tx, account_id, id)
        .await
        .map_err(db_error)?
        .ok_or(StatusCode::NOT_FOUND)?;
    // A publish never reactivates: an inactive automation is reactivated
    // explicitly, so a publish prepared before a deactivation cannot undo it.
    if found.status == "inactive" {
        return Err(StatusCode::CONFLICT);
    }
    let template = load_template(&mut tx, &found).await?;
    let (Some(toggles), Some(answers)) = (found.toggles.as_object(), found.answers.as_object())
    else {
        return Err(StatusCode::CONFLICT);
    };
    let (flow, trigger) = match compile(&template, toggles, answers) {
        Ok(compiled) => compiled,
        Err(errors) => return Ok(invalid(errors)),
    };
    if found.revision != body.revision || found.draft_flow.as_ref() != Some(&flow) {
        // The form must be saved before it is activated, so what goes live is
        // what the owner last saw validated.
        return Err(StatusCode::CONFLICT);
    }
    // Under the row lock a retry sees the first publisher's snapshot.
    // Leave its version and triggers intact, even after an identical save.
    if !found.has_unpublished_changes {
        tx.commit().await.map_err(db_error)?;
        return Ok(Json(Automation::from(found)).into_response());
    }
    automation::publish(&mut tx, account_id, id, &flow, &trigger, app.clock.now())
        .await
        .map_err(db_error)?;
    let published = automation::find(&mut tx, account_id, id)
        .await
        .map_err(db_error)?
        .ok_or(StatusCode::NOT_FOUND)?;
    tx.commit().await.map_err(db_error)?;
    Ok(Json(Automation::from(published)).into_response())
}

/// Stops an active automation: its triggers stop matching and its runs in
/// progress are cancelled (`automation_deactivated`), together with any of
/// its messages still waiting to be sent. Answers 409 unless it is active.
async fn deactivate(
    State(app): State<AppState>,
    headers: HeaderMap,
    Path((account_id, id)): Path<(Uuid, Uuid)>,
) -> Result<Json<Automation>, StatusCode> {
    let mut tx = authorize(&app, &headers, account_id).await?;
    let found = automation::find_for_update(&mut tx, account_id, id)
        .await
        .map_err(db_error)?
        .ok_or(StatusCode::NOT_FOUND)?;
    if found.status != "active" {
        return Err(StatusCode::CONFLICT);
    }
    let now = app.clock.now();
    automation::set_status(&mut tx, account_id, id, "inactive", now)
        .await
        .map_err(db_error)?;
    automation::cancel_runs(
        &mut tx,
        account_id,
        id,
        automation::AUTOMATION_DEACTIVATED,
        now,
    )
    .await
    .map_err(db_error)?;
    let updated = automation::find(&mut tx, account_id, id)
        .await
        .map_err(db_error)?
        .ok_or(StatusCode::NOT_FOUND)?;
    tx.commit().await.map_err(db_error)?;
    Ok(Json(updated.into()))
}

/// Makes an inactive automation live again with the flow version and
/// triggers it had; unpublished changes stay in the draft. Answers 409 unless
/// it is inactive.
async fn reactivate(
    State(app): State<AppState>,
    headers: HeaderMap,
    Path((account_id, id)): Path<(Uuid, Uuid)>,
) -> Result<Json<Automation>, StatusCode> {
    let mut tx = authorize(&app, &headers, account_id).await?;
    let found = automation::find_for_update(&mut tx, account_id, id)
        .await
        .map_err(db_error)?
        .ok_or(StatusCode::NOT_FOUND)?;
    if found.status != "inactive" || found.live_version.is_none() {
        return Err(StatusCode::CONFLICT);
    }
    automation::set_status(&mut tx, account_id, id, "active", app.clock.now())
        .await
        .map_err(db_error)?;
    let updated = automation::find(&mut tx, account_id, id)
        .await
        .map_err(db_error)?
        .ok_or(StatusCode::NOT_FOUND)?;
    tx.commit().await.map_err(db_error)?;
    Ok(Json(updated.into()))
}

/// Deletes an automation permanently (the web asks for confirmation first).
/// Its runs in progress are cancelled and nothing more is sent for it.
async fn remove(
    State(app): State<AppState>,
    headers: HeaderMap,
    Path((account_id, id)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, StatusCode> {
    let mut tx = authorize(&app, &headers, account_id).await?;
    automation::find_for_update(&mut tx, account_id, id)
        .await
        .map_err(db_error)?
        .ok_or(StatusCode::NOT_FOUND)?;
    automation::delete(&mut tx, account_id, id, app.clock.now())
        .await
        .map_err(db_error)?;
    tx.commit().await.map_err(db_error)?;
    Ok(StatusCode::NO_CONTENT)
}
