//! Delivers one outbound message from the outbox.
//!
//! The message row is locked and must still be pending, so a retried or
//! duplicated job never sends it twice once it is recorded. Transport errors
//! and Meta's temporary errors fail the attempt (the queue retries it with
//! backoff); other Meta errors mark the message failed with a reason.

use anyhow::{Context, Result, bail};
use dmchat_channel_instagram::{
    graph::GraphError,
    send::{self, Recipient},
};
use dmchat_content::Message;
use dmchat_db::{account, contact, run};
use dmchat_jobs::Job;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::{Outcome, WorkerContext};

/// Meta's "this comment already has a private reply" subcode.
const PRIVATE_REPLY_ALREADY_SENT: i64 = 2_534_023;

pub async fn handle(ctx: &WorkerContext, conn: &mut PgConnection, job: &Job) -> Result<Outcome> {
    let account_id = job.account_id.context("send_outbound needs an Account")?;
    let id: Uuid = job
        .payload
        .get("outbound_message_id")
        .and_then(|v| v.as_str())
        .and_then(|v| v.parse().ok())
        .context("payload has no outbound_message_id")?;
    let Some(message) = run::find_outbound_for_update(conn, account_id, id).await? else {
        return Ok(Outcome::Done);
    };
    if message.status != "pending" {
        return Ok(Outcome::Done);
    }
    let credentials = account::credentials(conn, account_id)
        .await?
        .context("Account has no channel account")?;
    // The channel account stays locked until this job's transaction ends:
    // the token used below belongs to the Business connection that holds it
    // now, and a sign-in cannot swap it mid-send.
    if credentials.channel_account_id != message.channel_account_id {
        run::mark_failed(conn, account_id, id, None, None, "channel account changed").await?;
        return Ok(Outcome::Done);
    }
    if credentials.disconnected {
        run::mark_failed(conn, account_id, id, None, None, "account disconnected").await?;
        return Ok(Outcome::Done);
    }
    let token = ctx
        .token_key
        .decrypt(&credentials.business, &credentials.encrypted_token)
        .ok()
        .context("cannot decrypt the Business connection token")?;
    let content: Message = serde_json::from_value(message.content.clone().unwrap_or_default())
        .context("outbound message has no valid content")?;
    let contact_id;
    let recipient = match (message.kind.as_str(), &message.comment_id) {
        ("private_reply", Some(comment_id)) => Recipient::Comment(comment_id),
        ("message", _) => {
            contact_id = contact::identity(
                conn,
                account_id,
                message.contact_id,
                message.channel_account_id,
            )
            .await?
            .context("contact has no identity on this channel account")?
            .0;
            Recipient::Contact(&contact_id)
        }
        (other, _) => bail!("cannot send an outbound message of kind {other:?} yet"),
    };
    let sent = send::send_message(
        ctx.graph.as_ref(),
        &token,
        &credentials.external_id,
        recipient,
        &content,
    )
    .await;
    let now = ctx.clock.now();
    match sent {
        Ok(sent) => {
            run::mark_sent(conn, account_id, id, sent.message_id.as_deref(), now).await?;
        }
        Err(error @ GraphError::Transport(_)) => return Err(error.into()),
        Err(GraphError::Api {
            http_status,
            code,
            subcode,
            ..
        }) => {
            if is_temporary(http_status, code) {
                bail!("temporary Graph error {code} (HTTP {http_status})");
            }
            let reason = if subcode == Some(PRIVATE_REPLY_ALREADY_SENT) {
                "private reply already used"
            } else {
                "rejected by Instagram"
            };
            tracing::warn!(outbound_message_id = %id, code, ?subcode, reason, "send failed");
            run::mark_failed(conn, account_id, id, Some(code), subcode, reason).await?;
        }
    }
    Ok(Outcome::Done)
}

/// Throttling and server errors are worth retrying. The full error mapping
/// (token errors, blocked contacts, closed windows, per-account slowdown)
/// belongs to delivery reliability.
fn is_temporary(http_status: u16, code: i64) -> bool {
    http_status >= 500 || matches!(code, 1 | 2 | 4 | 17 | 32 | 613)
}
