//! Delivers one outbound message from the outbox.
//! A committed reservation fences a crash on either side of the HTTP call.
//! Retry only known rejections or failures before transmission.

use anyhow::{Context, Result};
use chrono::{DateTime, Duration, Utc};
use dmchat_channel_instagram::{
    graph::{GraphError, GraphUsage},
    send::{self, Recipient, Rejection},
};
use dmchat_content::Message;
use dmchat_db::{
    account::{self, SendSlot},
    contact, run,
};
use dmchat_jobs::Job;
use sqlx::{Connection, PgConnection};
use uuid::Uuid;

use crate::{Outcome, WorkerContext};

fn destination(job: &Job) -> Result<(Uuid, Uuid)> {
    let account_id = job.account_id.context("send_outbound needs an Account")?;
    let id: Uuid = job
        .payload
        .get("outbound_message_id")
        .and_then(|v| v.as_str())
        .and_then(|v| v.parse().ok())
        .context("payload has no outbound_message_id")?;
    Ok((account_id, id))
}

/// None means this claim reserved a send and may proceed after commit.
pub async fn reserve(
    ctx: &WorkerContext,
    conn: &mut PgConnection,
    job: &Job,
) -> Result<Option<Outcome>> {
    let (account_id, id) = destination(job)?;
    let Some(message) = run::find_outbound_for_update(conn, account_id, id).await? else {
        return Ok(Some(Outcome::Done));
    };
    if message.status == "sending" && message.sending_job_id == Some(job.id) {
        run::mark_failed(
            conn,
            account_id,
            id,
            None,
            None,
            run::DELIVERY_UNKNOWN_AFTER_INTERRUPTED_SEND,
        )
        .await?;
    }
    if message.status != "pending" {
        return Ok(Some(Outcome::Done));
    }
    // Fence stale workers before making a reservation that survives rollback.
    dmchat_jobs::lock_claim(conn, job).await?;
    match account::reserve_send_slot(conn, account_id, ctx.clock.now(), ctx.send_interval).await? {
        SendSlot::Reserved => {}
        SendSlot::Wait(next) => return Ok(Some(Outcome::Postpone(next))),
        SendSlot::Missing => {
            run::mark_failed(conn, account_id, id, None, None, NO_CHANNEL_ACCOUNT).await?;
            return Ok(Some(Outcome::Done));
        }
    }
    run::reserve_send(conn, account_id, id, job.id).await?;
    Ok(None)
}

/// Marks an error raised before the Graph request was made: nothing reached
/// Meta, so the reservation can be released (see [`settle`]).
#[derive(Debug)]
struct BeforeRequest;

impl std::fmt::Display for BeforeRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("send failed before the request")
    }
}

const NO_CHANNEL_ACCOUNT: &str = "Account has no channel account";

/// Sends and follow status lookups share the same account and app limits.
pub(super) async fn cool_down(
    ctx: &WorkerContext,
    conn: &mut PgConnection,
    account_id: Uuid,
    code: i64,
    usage: GraphUsage,
    count: i32,
    deadline: Option<DateTime<Utc>>,
) -> Result<DateTime<Utc>> {
    let now = ctx.clock.now();
    let delay = match usage.regain_minutes {
        Some(minutes) if minutes > 0 => {
            // A lookup has an attempt limit instead of a message deadline.
            let remaining =
                deadline.map_or(ctx.throttle_budget, |end| (end - now).max(Duration::zero()));
            if minutes > remaining.num_minutes() as u64 {
                remaining
            } else {
                Duration::minutes(minutes as i64)
            }
        }
        _ => {
            let exponent = count.clamp(1, 16) - 1;
            Duration::seconds((30_i64 << exponent).min(15 * 60))
        }
    };
    let resume_at = deadline.map_or(now + delay, |end| (now + delay).min(end));
    account::slow_sends(conn, account_id, resume_at, resume_at + delay).await?;
    if code == 4 {
        account::slow_app(conn, resume_at).await?;
    }
    Ok(resume_at)
}

pub async fn handle(ctx: &WorkerContext, conn: &mut PgConnection, job: &Job) -> Result<Outcome> {
    let (account_id, id) = destination(job)?;
    let Some(message) = run::find_outbound_for_update(conn, account_id, id)
        .await
        .context(BeforeRequest)?
    else {
        return Ok(Outcome::Done);
    };
    if message.status != "sending" || message.sending_job_id != Some(job.id) {
        return Ok(Outcome::Done);
    }
    let mut grant = conn.begin().await.context(BeforeRequest)?;
    // The channel account stays locked through the HTTP call:
    // the token used below belongs to the Business connection that holds it
    // now, and a sign-in cannot swap it mid-send.
    let prepared = prepare(ctx, &mut grant, account_id, &message)
        .await
        .context(BeforeRequest)?;
    let (credentials, token, request) = match prepared {
        Ok(prepared) => prepared,
        Err(Unsendable::Postpone) => {
            grant.rollback().await.context(BeforeRequest)?;
            run::release_send(conn, account_id, id)
                .await
                .context(BeforeRequest)?;
            return Ok(Outcome::Postpone(ctx.clock.now()));
        }
        Err(Unsendable::Fail(reason)) => {
            grant.rollback().await.context(BeforeRequest)?;
            tracing::warn!(outbound_message_id = %id, reason, "message cannot be sent");
            run::mark_failed(conn, account_id, id, None, None, reason)
                .await
                .context(BeforeRequest)?;
            return Ok(Outcome::Done);
        }
    };
    let graph = ctx.graph.as_ref();
    let ig = &credentials.external_id;
    let sent = match &request {
        Request::Like(comment_id) => send::like_comment(graph, &token, ig, comment_id).await,
        Request::PublicReply { comment_id, text } => {
            send::public_reply(graph, &token, comment_id, text).await
        }
        Request::PrivateReply {
            comment_id,
            content,
        } => send::send_message(graph, &token, ig, Recipient::Comment(comment_id), content).await,
        Request::Message {
            contact_id,
            content,
        } => send::send_message(graph, &token, ig, Recipient::Contact(contact_id), content).await,
    };
    // Release the channel lock before updating the Business connection.
    // Sign-in takes those locks in the opposite order.
    grant.rollback().await?;
    let now = ctx.clock.now();
    match sent {
        Ok(sent) => {
            if sent.message_id.is_none()
                && matches!(message.kind.as_str(), "private_reply" | "message")
            {
                // Its echo cannot be matched: it may be taken for a human reply.
                tracing::warn!(outbound_message_id = %id, "message sent without a platform message id");
            }
            run::mark_sent(conn, account_id, id, sent.message_id.as_deref(), now).await?;
        }
        Err(GraphError::NotSent) => {
            let reason = "could not connect to Instagram";
            if job.attempts + 1 < job.max_attempts {
                run::release_send(conn, account_id, id).await?;
            } else {
                run::mark_failed(conn, account_id, id, None, None, reason).await?;
            }
            return Ok(Outcome::Retry(reason));
        }
        Err(GraphError::Transport(_)) => {
            run::mark_failed(
                conn,
                account_id,
                id,
                None,
                None,
                run::DELIVERY_UNKNOWN_AFTER_TRANSPORT_ERROR,
            )
            .await?;
        }
        Err(GraphError::Api {
            http_status,
            code,
            subcode,
            usage,
            ..
        }) => {
            let rejection = send::rejection(http_status, code, subcode);
            let reason = match rejection {
                Rejection::BrokenConnection if message.grant_rejected => {
                    run::mark_failed(
                        conn,
                        account_id,
                        id,
                        Some(code),
                        subcode,
                        "Instagram rejected access again after sign-in",
                    )
                    .await?;
                    return Ok(Outcome::Done);
                }
                Rejection::BrokenConnection => {
                    account::break_connection(conn, account_id, &credentials).await?;
                    run::await_sign_in(conn, account_id, id).await?;
                    return Ok(Outcome::Postpone(now));
                }
                Rejection::Permanent(reason) => reason,
                Rejection::Throttled => {
                    return throttled(ctx, conn, account_id, &message, code, subcode, usage).await;
                }
                Rejection::Temporary => "Instagram temporarily unavailable",
            };
            if !matches!(rejection, Rejection::Permanent(_)) {
                if job.attempts + 1 < job.max_attempts {
                    run::release_send(conn, account_id, id).await?;
                } else {
                    run::mark_failed(conn, account_id, id, Some(code), subcode, reason).await?;
                }
                return Ok(Outcome::Retry(reason));
            }
            tracing::warn!(outbound_message_id = %id, code, ?subcode, reason, "send failed");
            run::mark_failed(conn, account_id, id, Some(code), subcode, reason).await?;
        }
    }
    Ok(Outcome::Done)
}

/// Why a reserved message is not sent now; decided before any request.
enum Unsendable {
    /// The Business connection is broken: wait for a sign-in.
    Postpone,
    /// It can never be sent as it is.
    Fail(&'static str),
}

/// One Graph request, fully decided before the call.
enum Request {
    Like(String),
    PublicReply {
        comment_id: String,
        text: String,
    },
    PrivateReply {
        comment_id: String,
        content: Message,
    },
    Message {
        contact_id: String,
        content: Message,
    },
}

type Prepared = (account::Credentials, String, Request);

/// Everything the request needs. Database errors are returned as `Err`;
/// conditions that retrying cannot change as [`Unsendable::Fail`].
async fn prepare(
    ctx: &WorkerContext,
    grant: &mut PgConnection,
    account_id: Uuid,
    message: &run::Outbound,
) -> Result<Result<Prepared, Unsendable>> {
    let Some(credentials) = account::credentials(grant, account_id).await? else {
        return Ok(Err(Unsendable::Fail(NO_CHANNEL_ACCOUNT)));
    };
    if credentials.channel_account_id != message.channel_account_id {
        return Ok(Err(Unsendable::Fail("channel account changed")));
    }
    if credentials.disconnected {
        return Ok(Err(if credentials.broken {
            Unsendable::Postpone
        } else {
            Unsendable::Fail("account disconnected")
        }));
    }
    let Ok(token) = ctx
        .token_key
        .decrypt(&credentials.business, &credentials.encrypted_token)
    else {
        return Ok(Err(Unsendable::Fail(
            "cannot decrypt the Business connection token",
        )));
    };
    const INVALID: Unsendable = Unsendable::Fail("outbound message has no valid content");
    let content = || serde_json::from_value::<Message>(message.content.clone().unwrap_or_default());
    let comment_id = message.comment_id.clone();
    let request = match (message.kind.as_str(), comment_id) {
        ("like", Some(comment_id)) => Request::Like(comment_id),
        ("public_reply", Some(comment_id)) => {
            let Some(text) = message
                .content
                .as_ref()
                .and_then(|v| v.get("text")?.as_str())
            else {
                return Ok(Err(INVALID));
            };
            Request::PublicReply {
                comment_id,
                text: text.to_owned(),
            }
        }
        ("private_reply", Some(comment_id)) => {
            let Ok(content) = content() else {
                return Ok(Err(INVALID));
            };
            Request::PrivateReply {
                comment_id,
                content,
            }
        }
        ("message", _) => {
            let Ok(content) = content() else {
                return Ok(Err(INVALID));
            };
            let Some((contact_id, ..)) = contact::identity(
                grant,
                account_id,
                message.contact_id,
                message.channel_account_id,
            )
            .await?
            else {
                return Ok(Err(Unsendable::Fail(
                    "contact has no identity on this channel account",
                )));
            };
            Request::Message {
                contact_id,
                content,
            }
        }
        _ => {
            return Ok(Err(Unsendable::Fail(
                "outbound message kind cannot be sent yet",
            )));
        }
    };
    Ok(Ok((credentials, token, request)))
}

/// Waits out Meta's rolling rate-limit windows without charging job attempts:
/// the message backs off for up to the throttle budget, then fails. The head
/// send stays pending, so later sends of its partition keep their order.
async fn throttled(
    ctx: &WorkerContext,
    conn: &mut PgConnection,
    account_id: Uuid,
    message: &run::Outbound,
    code: i64,
    subcode: Option<i64>,
    usage: GraphUsage,
) -> Result<Outcome> {
    let now = ctx.clock.now();
    let since = message.throttled_since.unwrap_or(now);
    let deadline = since + ctx.throttle_budget;
    if now >= deadline {
        run::mark_failed(
            conn,
            account_id,
            message.id,
            Some(code),
            subcode,
            "Instagram rate limit reached",
        )
        .await?;
        return Ok(Outcome::Done);
    }
    let count = message.throttle_count + 1;
    run::await_throttle(conn, account_id, message.id, since, count).await?;
    let resume_at = cool_down(ctx, conn, account_id, code, usage, count, Some(deadline)).await?;
    Ok(Outcome::Postpone(resume_at))
}

/// Resolves the reservation of a send attempt that ended in an error, in the
/// transaction recording that attempt. `retrying` tells whether the job will
/// run again. An error before the request releases a message the job will
/// retry and fails it otherwise; any other error leaves the next attempt to
/// record an unknown delivery, or records it now when there is none.
pub async fn settle(
    conn: &mut PgConnection,
    job: &Job,
    error: &anyhow::Error,
    retrying: bool,
) -> Result<()> {
    let Ok((account_id, id)) = destination(job) else {
        return Ok(());
    };
    let failure = match (error.downcast_ref::<BeforeRequest>().is_some(), retrying) {
        (true, true) => None,
        (true, false) => Some("could not prepare the send"),
        (false, true) => return Ok(()),
        (false, false) => Some(run::DELIVERY_UNKNOWN_AFTER_INTERRUPTED_SEND),
    };
    run::settle_send(conn, account_id, id, job.id, failure).await?;
    Ok(())
}
