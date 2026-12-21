//! Automations, their flow versions and live triggers.
//!
//! Every function runs inside an Account-scoped transaction
//! ([`crate::account::begin`]) and also filters on `account_id` explicitly.

use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::{FromRow, PgConnection};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, FromRow)]
pub struct Automation {
    pub id: Uuid,
    pub status: String,
    pub template_id: String,
    pub template_version: i32,
    pub toggles: Value,
    pub answers: Value,
    pub draft_flow: Option<Value>,
    /// Number of the live flow version, if published.
    pub live_version: Option<i32>,
    /// The draft differs from the live flow version (or nothing is live yet).
    pub has_unpublished_changes: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

const SELECT: &str = "SELECT a.id, a.status, a.template_id, a.template_version, a.toggles,
        a.answers, a.draft_flow, v.number AS live_version,
        (v.id IS NULL OR a.draft_flow IS DISTINCT FROM v.flow
         OR jsonb_build_object('toggles', a.toggles, 'answers', a.answers) IS DISTINCT FROM v.source
        ) AS has_unpublished_changes,
        a.created_at, a.updated_at
   FROM automation a
   LEFT JOIN flow_version v ON v.account_id = a.account_id AND v.id = a.live_flow_version_id";

pub struct NewAutomation<'a> {
    pub template_id: &'a str,
    pub template_version: i32,
    pub toggles: &'a Value,
    pub answers: &'a Value,
}

pub async fn create(
    conn: &mut PgConnection,
    account_id: Uuid,
    new: NewAutomation<'_>,
    now: DateTime<Utc>,
) -> sqlx::Result<Uuid> {
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO automation (id, account_id, template_id, template_version, toggles, answers,
                                 created_at, updated_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $7)",
    )
    .bind(id)
    .bind(account_id)
    .bind(new.template_id)
    .bind(new.template_version)
    .bind(new.toggles)
    .bind(new.answers)
    .bind(now)
    .execute(conn)
    .await?;
    Ok(id)
}

/// The Account's automations, newest first.
pub async fn list(conn: &mut PgConnection, account_id: Uuid) -> sqlx::Result<Vec<Automation>> {
    sqlx::query_as(&format!(
        "{SELECT} WHERE a.account_id = $1 ORDER BY a.created_at DESC, a.id"
    ))
    .bind(account_id)
    .fetch_all(conn)
    .await
}

pub async fn find(
    conn: &mut PgConnection,
    account_id: Uuid,
    id: Uuid,
) -> sqlx::Result<Option<Automation>> {
    sqlx::query_as(&format!("{SELECT} WHERE a.account_id = $1 AND a.id = $2"))
        .bind(account_id)
        .bind(id)
        .fetch_optional(conn)
        .await
}

/// Saves the form and its rendered draft flow. Never touches the live
/// version. Returns `false` when the automation does not exist.
pub async fn save_draft(
    conn: &mut PgConnection,
    account_id: Uuid,
    id: Uuid,
    toggles: &Value,
    answers: &Value,
    draft_flow: &Value,
    now: DateTime<Utc>,
) -> sqlx::Result<bool> {
    let result = sqlx::query(
        "UPDATE automation SET toggles = $3, answers = $4, draft_flow = $5, updated_at = $6
          WHERE account_id = $1 AND id = $2",
    )
    .bind(account_id)
    .bind(id)
    .bind(toggles)
    .bind(answers)
    .bind(draft_flow)
    .bind(now)
    .execute(conn)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// A comment trigger as stored.
#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct CommentTriggerRow {
    pub id: Uuid,
    pub automation_id: Uuid,
    pub post_scope: String,
    pub media_id: Option<String>,
    pub keywords: Vec<String>,
    pub exclude_keywords: Vec<String>,
    pub include_replies: bool,
}

/// Publishes the draft: freezes `flow` into a new flow version, makes it the
/// live one, replaces the live triggers and marks the automation active.
/// Returns the new version number.
pub async fn publish(
    conn: &mut PgConnection,
    account_id: Uuid,
    id: Uuid,
    flow: &Value,
    trigger: &CommentTriggerRow,
    now: DateTime<Utc>,
) -> sqlx::Result<i32> {
    // Serialise concurrent publishes of the same automation.
    sqlx::query("SELECT 1 FROM automation WHERE account_id = $1 AND id = $2 FOR UPDATE")
        .bind(account_id)
        .bind(id)
        .fetch_one(&mut *conn)
        .await?;
    let version_id = Uuid::new_v4();
    let number: i32 = sqlx::query_scalar(
        "INSERT INTO flow_version (id, account_id, automation_id, number, flow, source, created_at)
         SELECT $1, $2, $3, coalesce(max(number), 0) + 1, $4,
                (SELECT jsonb_build_object('toggles', toggles, 'answers', answers)
                   FROM automation WHERE account_id = $2 AND id = $3),
                $5
           FROM flow_version WHERE account_id = $2 AND automation_id = $3
         RETURNING number",
    )
    .bind(version_id)
    .bind(account_id)
    .bind(id)
    .bind(flow)
    .bind(now)
    .fetch_one(&mut *conn)
    .await?;
    sqlx::query(
        "UPDATE automation SET status = 'active', live_flow_version_id = $3, updated_at = $4
          WHERE account_id = $1 AND id = $2",
    )
    .bind(account_id)
    .bind(id)
    .bind(version_id)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    sqlx::query("DELETE FROM trigger WHERE account_id = $1 AND automation_id = $2")
        .bind(account_id)
        .bind(id)
        .execute(&mut *conn)
        .await?;
    sqlx::query(
        "INSERT INTO trigger (id, account_id, automation_id, kind, post_scope, media_id, keywords,
                              exclude_keywords, include_replies, created_at)
         VALUES ($1, $2, $3, 'comment', $4, $5, $6, $7, $8, $9)",
    )
    .bind(Uuid::new_v4())
    .bind(account_id)
    .bind(id)
    .bind(&trigger.post_scope)
    .bind(&trigger.media_id)
    .bind(&trigger.keywords)
    .bind(&trigger.exclude_keywords)
    .bind(trigger.include_replies)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    Ok(number)
}

/// Comment triggers of active automations, newest automation first.
pub async fn live_comment_triggers(
    conn: &mut PgConnection,
    account_id: Uuid,
) -> sqlx::Result<Vec<CommentTriggerRow>> {
    sqlx::query_as(
        "SELECT t.id, t.automation_id, t.post_scope, t.media_id, t.keywords, t.exclude_keywords,
                t.include_replies
           FROM trigger t
           JOIN automation a ON a.account_id = t.account_id AND a.id = t.automation_id
          WHERE t.account_id = $1 AND t.kind = 'comment' AND a.status = 'active'
            AND a.live_flow_version_id IS NOT NULL
          ORDER BY a.created_at DESC, a.id, t.created_at",
    )
    .bind(account_id)
    .fetch_all(conn)
    .await
}

/// The live flow version of an active automation: `(id, flow)`.
pub async fn live_flow(
    conn: &mut PgConnection,
    account_id: Uuid,
    automation_id: Uuid,
) -> sqlx::Result<Option<(Uuid, Value)>> {
    sqlx::query_as(
        "SELECT v.id, v.flow FROM automation a
           JOIN flow_version v ON v.account_id = a.account_id AND v.id = a.live_flow_version_id
          WHERE a.account_id = $1 AND a.id = $2 AND a.status = 'active'",
    )
    .bind(account_id)
    .bind(automation_id)
    .fetch_optional(conn)
    .await
}
