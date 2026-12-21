//! Synthetic webhook payloads, shaped like Meta's deliveries. Ids are made
//! up; never paste captured payloads here.

use serde_json::{Value, json};

/// A delivery wrapping the given entries.
pub fn delivery(entries: Vec<Value>) -> Value {
    json!({ "object": "instagram", "entry": entries })
}

/// A root comment on a post of Instagram account `ig_account_id`.
pub fn comment(ig_account_id: &str, comment_id: &str, text: &str) -> Value {
    delivery(vec![comment_entry(ig_account_id, comment_id, text)])
}

/// Post the default fixtures comment on.
pub const MEDIA_ID: &str = "8000000000000001";
/// Author (IGSID) of the default fixtures.
pub const CONTACT_ID: &str = "9000000000000001";

/// The `entry[]` item of a comment, for building batched deliveries.
pub fn comment_entry(ig_account_id: &str, comment_id: &str, text: &str) -> Value {
    Comment::new(comment_id, text).entry(ig_account_id)
}

/// A comment with every field adjustable.
#[derive(Debug, Clone)]
pub struct Comment {
    pub id: String,
    pub text: String,
    pub media_id: String,
    pub from_id: String,
    pub from_username: Option<String>,
    pub parent_id: Option<String>,
}

impl Comment {
    /// A root comment by [`CONTACT_ID`] on [`MEDIA_ID`].
    pub fn new(comment_id: &str, text: &str) -> Self {
        Self {
            id: comment_id.into(),
            text: text.into(),
            media_id: MEDIA_ID.into(),
            from_id: CONTACT_ID.into(),
            from_username: None,
            parent_id: None,
        }
    }

    pub fn on(mut self, media_id: &str) -> Self {
        self.media_id = media_id.into();
        self
    }

    pub fn by(mut self, from_id: &str) -> Self {
        self.from_id = from_id.into();
        self
    }

    /// The author's username at the time of the comment (default:
    /// `contact_<from_id>`).
    pub fn named(mut self, username: &str) -> Self {
        self.from_username = Some(username.into());
        self
    }

    /// A reply inside the thread of `parent_id`.
    pub fn reply_to(mut self, parent_id: &str) -> Self {
        self.parent_id = Some(parent_id.into());
        self
    }

    pub fn entry(&self, ig_account_id: &str) -> Value {
        let mut value = json!({
            "id": self.id,
            "text": self.text,
            "from": {
                "id": self.from_id,
                "username": self.from_username.clone().unwrap_or_else(|| format!("contact_{}", self.from_id)),
            },
            "media": { "id": self.media_id, "media_product_type": "FEED" }
        });
        if let Some(parent) = &self.parent_id {
            value["parent_id"] = json!(parent);
        }
        json!({
            "id": ig_account_id,
            "time": 1_893_456_000,
            "changes": [{ "field": "comments", "value": value }]
        })
    }

    /// A whole delivery holding this comment.
    pub fn delivery(&self, ig_account_id: &str) -> Value {
        delivery(vec![self.entry(ig_account_id)])
    }
}

/// The `entry[]` item of an echo: a message Instagram account
/// `ig_account_id` sent to contact `to` (DMChat's send or a human reply).
pub fn echo_entry(ig_account_id: &str, to: &str, mid: &str, text: &str) -> Value {
    json!({
        "id": ig_account_id,
        "time": 1_893_456_000,
        "messaging": [{
            "sender": { "id": ig_account_id },
            "recipient": { "id": to },
            "timestamp": 1_893_456_000_000_i64,
            "message": { "mid": mid, "is_echo": true, "text": text }
        }]
    })
}

/// A delivery holding one echo (see [`echo_entry`]).
pub fn echo(ig_account_id: &str, to: &str, mid: &str, text: &str) -> Value {
    delivery(vec![echo_entry(ig_account_id, to, mid, text)])
}
