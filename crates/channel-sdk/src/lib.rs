//! Contracts shared by channel adapters.
//!
//! A webhook delivery is split into [`WebhookEntry`] values, one per channel
//! account it addresses. Normalised events (`CommentCreated`,
//! `MessageReceived`, ...) are added here by the tickets that
//! process them.

use serde::{Deserialize, Serialize};

/// The messaging channel a channel account belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelKind {
    Instagram,
}

impl ChannelKind {
    /// Stable identifier stored in the database (`channel` columns).
    pub fn as_str(self) -> &'static str {
        match self {
            ChannelKind::Instagram => "instagram",
        }
    }
}

/// One item of a webhook delivery, addressed to a single channel account.
#[derive(Debug, Clone, PartialEq)]
pub struct WebhookEntry {
    /// The platform id of the channel account (for Instagram, `entry[].id`).
    pub channel_account_id: String,
    /// The raw entry object, parsed into events by the channel adapter.
    pub body: serde_json::Value,
}

/// A normalised inbound event of a channel account.
///
/// Later tickets add `MessageReceived` and `MessageRead`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ChannelEvent {
    CommentCreated(CommentCreated),
    MessageEchoed(MessageEchoed),
    ButtonTapped(ButtonTapped),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ButtonTapped {
    pub from_id: String,
    pub mid: String,
    pub payload: String,
}

/// Someone commented on a post of the channel account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommentCreated {
    /// Platform comment id; unique per channel account.
    pub comment_id: String,
    /// Platform id of the post.
    pub media_id: String,
    pub text: String,
    /// The author's platform id (for Instagram, the IGSID, or the account's
    /// own id when the account itself commented).
    pub from_id: String,
    pub from_username: Option<String>,
    /// The comment this one replies to; `None` for a root comment.
    pub parent_id: Option<String>,
}

/// A message the channel account sent, echoed back by the channel: either
/// one of DMChat's sends or a message someone sent from the channel's own
/// app (a human reply).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageEchoed {
    /// Platform message id; the same id the send API returned for DMChat's
    /// own sends.
    pub mid: String,
    /// The contact's platform id (the recipient of the message).
    pub to_id: String,
    // No text: Release 0 has no inbox, so the owner's messages are not kept.
}
