//! Activity of an automation: its runs, newest first, and each run's steps
//! and messages.
//!
//! Routes are under `/api/accounts/{account_id}/automations/{id}` and require
//! a session granting that Account; other Accounts' automations and runs
//! answer 404. Reasons are sent as stored (stable codes such as `superseded`,
//! or readable send failure reasons); the front end maps them to text and
//! shows unknown ones as they are.

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    routing::get,
};
use chrono::{DateTime, Utc};
use dmchat_db::{activity, automation, run};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    AppState,
    auth::{authorize, db_error},
};

const DEFAULT_PAGE: i64 = 25;
const MAX_PAGE: i64 = 100;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/accounts/{account_id}/automations/{id}/runs", get(list))
        .route(
            "/accounts/{account_id}/automations/{id}/runs/{run_id}",
            get(detail),
        )
}

/// How a run stands or ended.
#[derive(Serialize, TS)]
#[ts(export, export_to = "../../../web/src/generated/")]
#[serde(rename_all = "snake_case")]
enum RunOutcome {
    Running,
    /// Waiting for an answer or a delay.
    Waiting,
    Completed,
    Cancelled,
    Failed,
}

fn outcome(status: &str) -> RunOutcome {
    match status {
        "running" => RunOutcome::Running,
        "waiting_question" | "waiting_delay" => RunOutcome::Waiting,
        "completed" => RunOutcome::Completed,
        "cancelled" => RunOutcome::Cancelled,
        _ => RunOutcome::Failed,
    }
}

/// What started a run.
#[derive(Serialize, TS)]
#[ts(export, export_to = "../../../web/src/generated/")]
#[serde(rename_all = "snake_case")]
enum StartedBy {
    /// A comment matched a trigger.
    Comment,
    /// The contact tapped a button of an earlier message (ADR-0002).
    Tap,
}

fn started_by(origin_comment_id: &Option<String>) -> StartedBy {
    if origin_comment_id.is_some() {
        StartedBy::Comment
    } else {
        StartedBy::Tap
    }
}

#[derive(Serialize, TS)]
#[ts(export, export_to = "../../../web/src/generated/")]
struct RunSummary {
    id: Uuid,
    outcome: RunOutcome,
    started_by: StartedBy,
    /// Why the run was cancelled (e.g. `superseded`, `human_reply`).
    cancel_reason: Option<String>,
    /// Why the run failed.
    error: Option<String>,
    /// The contact's Instagram username, when known.
    username: Option<String>,
    /// Messages of the run that ended without being sent.
    failed_messages: u32,
    /// Messages whose delivery is unknown: the request went out but its
    /// answer was lost, so Instagram may have delivered them.
    unknown_messages: u32,
    #[ts(type = "string")]
    started_at: DateTime<Utc>,
    #[ts(type = "string | null")]
    ended_at: Option<DateTime<Utc>>,
}

/// One page of an automation's Activity.
#[derive(Serialize, TS)]
#[ts(export, export_to = "../../../web/src/generated/")]
struct RunPage {
    runs: Vec<RunSummary>,
    /// Pass as `cursor` to get the next (older) page; absent on the last one.
    next_cursor: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct PageQuery {
    cursor: Option<String>,
    limit: Option<i64>,
}

impl PageQuery {
    /// Where the page starts and its size; 400 when either is not valid.
    pub(crate) fn parse(&self) -> Result<(Option<activity::Cursor>, i64), StatusCode> {
        let after = match self.cursor.as_deref() {
            Some(value) => Some(decode(value).ok_or(StatusCode::BAD_REQUEST)?),
            None => None,
        };
        let limit = self.limit.unwrap_or(DEFAULT_PAGE);
        if !(1..=MAX_PAGE).contains(&limit) {
            return Err(StatusCode::BAD_REQUEST);
        }
        Ok((after, limit))
    }
}

/// Cursors are opaque to clients: `<time, µs since epoch>.<id>` of the last
/// item.
pub(crate) fn encode(cursor: activity::Cursor) -> String {
    format!("{}.{}", cursor.created_at.timestamp_micros(), cursor.id)
}

fn decode(value: &str) -> Option<activity::Cursor> {
    let (micros, id) = value.split_once('.')?;
    Some(activity::Cursor {
        created_at: DateTime::from_timestamp_micros(micros.parse().ok()?)?,
        id: id.parse().ok()?,
    })
}

async fn list(
    State(app): State<AppState>,
    headers: HeaderMap,
    Path((account_id, id)): Path<(Uuid, Uuid)>,
    Query(query): Query<PageQuery>,
) -> Result<Json<RunPage>, StatusCode> {
    let (after, limit) = query.parse()?;
    let mut tx = authorize(&app, &headers, account_id).await?;
    automation::find(&mut tx, account_id, id)
        .await
        .map_err(db_error)?
        .ok_or(StatusCode::NOT_FOUND)?;
    let mut rows = activity::runs(&mut tx, account_id, id, after, limit + 1)
        .await
        .map_err(db_error)?;
    tx.commit().await.map_err(db_error)?;
    let next_cursor = if rows.len() as i64 > limit {
        rows.truncate(limit as usize);
        rows.last().map(|r| {
            encode(activity::Cursor {
                created_at: r.created_at,
                id: r.id,
            })
        })
    } else {
        None
    };
    Ok(Json(RunPage {
        runs: rows
            .into_iter()
            .map(|r| RunSummary {
                id: r.id,
                outcome: outcome(&r.status),
                started_by: started_by(&r.origin_comment_id),
                cancel_reason: r.cancel_reason,
                error: r.error,
                username: r.username,
                failed_messages: u32::try_from(r.failed_messages).unwrap_or(u32::MAX),
                unknown_messages: u32::try_from(r.unknown_messages).unwrap_or(u32::MAX),
                started_at: r.created_at,
                ended_at: r.ended_at,
            })
            .collect(),
        next_cursor,
    }))
}

#[derive(Serialize, TS)]
#[ts(export, export_to = "../../../web/src/generated/")]
struct StepExecution {
    node_id: Uuid,
    /// Kind of step, e.g. `send_message`, `like_comment`, `public_reply`.
    node_type: String,
    #[ts(type = "string")]
    executed_at: DateTime<Utc>,
}

#[derive(Serialize, TS)]
#[ts(export, export_to = "../../../web/src/generated/")]
#[serde(rename_all = "snake_case")]
enum MessageStatus {
    /// Queued or being delivered.
    Pending,
    Sent,
    /// Ended without being sent; `error_reason` says why.
    Failed,
    /// The send was attempted but its outcome was lost: Instagram may have
    /// delivered it. `error_reason` says what happened.
    Unknown,
}

#[derive(Serialize, TS)]
#[ts(export, export_to = "../../../web/src/generated/")]
struct SentMessage {
    id: Uuid,
    node_id: Option<Uuid>,
    /// `private_reply`, `message`, `public_reply` or `like`.
    kind: String,
    status: MessageStatus,
    text: Option<String>,
    error_reason: Option<String>,
    #[ts(type = "number | null")]
    error_code: Option<i64>,
    #[ts(type = "number | null")]
    error_subcode: Option<i64>,
    #[ts(type = "string")]
    queued_at: DateTime<Utc>,
    #[ts(type = "string | null")]
    sent_at: Option<DateTime<Utc>>,
}

#[derive(Serialize, TS)]
#[ts(export, export_to = "../../../web/src/generated/")]
struct RunDetail {
    id: Uuid,
    outcome: RunOutcome,
    started_by: StartedBy,
    cancel_reason: Option<String>,
    error: Option<String>,
    username: Option<String>,
    /// Number of the flow version the run followed.
    flow_version: i32,
    /// The comment that started the run.
    comment_text: Option<String>,
    #[ts(type = "string")]
    started_at: DateTime<Utc>,
    #[ts(type = "string | null")]
    ended_at: Option<DateTime<Utc>>,
    /// Steps executed, in order.
    steps: Vec<StepExecution>,
    /// Messages and comment actions, in the order they were queued.
    messages: Vec<SentMessage>,
}

async fn detail(
    State(app): State<AppState>,
    headers: HeaderMap,
    Path((account_id, id, run_id)): Path<(Uuid, Uuid, Uuid)>,
) -> Result<Json<RunDetail>, StatusCode> {
    let mut tx = authorize(&app, &headers, account_id).await?;
    let run = activity::run(&mut tx, account_id, id, run_id)
        .await
        .map_err(db_error)?
        .ok_or(StatusCode::NOT_FOUND)?;
    let steps = activity::steps(&mut tx, account_id, run_id)
        .await
        .map_err(db_error)?;
    let messages = activity::messages(&mut tx, account_id, run_id)
        .await
        .map_err(db_error)?;
    tx.commit().await.map_err(db_error)?;
    Ok(Json(RunDetail {
        id: run.id,
        outcome: outcome(&run.status),
        started_by: started_by(&run.origin_comment_id),
        cancel_reason: run.cancel_reason,
        error: run.error,
        username: run.username,
        flow_version: run.flow_version,
        comment_text: run.comment_text,
        started_at: run.created_at,
        ended_at: run.ended_at,
        steps: steps
            .into_iter()
            .map(|s| StepExecution {
                node_id: s.node_id,
                node_type: s.node_type,
                executed_at: s.created_at,
            })
            .collect(),
        messages: messages
            .into_iter()
            .map(|m| SentMessage {
                id: m.id,
                node_id: m.node_id,
                kind: m.kind,
                status: match m.status.as_str() {
                    "sent" => MessageStatus::Sent,
                    "failed"
                        if m.error_reason
                            .as_deref()
                            .is_some_and(|r| run::DELIVERY_UNKNOWN.contains(&r)) =>
                    {
                        MessageStatus::Unknown
                    }
                    "failed" => MessageStatus::Failed,
                    _ => MessageStatus::Pending,
                },
                text: m.text,
                error_reason: m.error_reason,
                error_code: m.error_code,
                error_subcode: m.error_subcode,
                queued_at: m.created_at,
                sent_at: m.sent_at,
            })
            .collect(),
    }))
}
