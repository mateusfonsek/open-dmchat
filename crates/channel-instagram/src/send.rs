//! Sending messages and responding to comments.
//!
//! A private reply addresses the comment (`recipient.comment_id`), a regular
//! message the contact (`recipient.id`). Text with buttons becomes a button
//! template (text ≤ 640 characters, 1–3 `web_url` / `postback` buttons);
//! quick replies are not used for buttons.

use dmchat_content::{ButtonAction, Message};
use serde_json::{Value, json};

use crate::graph::{GraphApi, GraphError, GraphMethod, GraphRequest};
use crate::message_id;

/// Who a message is addressed to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recipient<'a> {
    /// A private reply to this comment (one per comment).
    Comment(&'a str),
    /// A message in this contact's thread (IGSID).
    Contact(&'a str),
}

/// The JSON body of a send.
pub fn body(recipient: Recipient<'_>, message: &Message) -> Value {
    let recipient = match recipient {
        Recipient::Comment(id) => json!({ "comment_id": id }),
        Recipient::Contact(id) => json!({ "id": id }),
    };
    let message = if message.buttons.is_empty() {
        json!({ "text": message.text })
    } else {
        let buttons: Vec<Value> = message
            .buttons
            .iter()
            .map(|b| match &b.action {
                ButtonAction::Url { url } => {
                    json!({ "type": "web_url", "url": url, "title": b.title })
                }
                ButtonAction::Postback { payload } => {
                    json!({ "type": "postback", "payload": payload, "title": b.title })
                }
            })
            .collect();
        json!({
            "attachment": {
                "type": "template",
                "payload": {
                    "template_type": "button",
                    "text": message.text,
                    "buttons": buttons,
                }
            }
        })
    };
    json!({ "recipient": recipient, "message": message })
}

/// Meta's answer to a successful send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sent {
    /// Of a message: in [`message_id::canonical`] form, so an echo's `mid` can
    /// be matched with it.
    pub message_id: Option<String>,
    pub recipient_id: Option<String>,
}

pub async fn like_comment(
    api: &dyn GraphApi,
    token: &str,
    ig_id: &str,
    comment_id: &str,
) -> Result<Sent, GraphError> {
    api.call(
        GraphRequest::new(GraphMethod::Post, format!("/{ig_id}/likes"), token)
            .json(json!({"comment_id": comment_id})),
    )
    .await?;
    Ok(Sent {
        message_id: None,
        recipient_id: None,
    })
}

pub async fn public_reply(
    api: &dyn GraphApi,
    token: &str,
    comment_id: &str,
    text: &str,
) -> Result<Sent, GraphError> {
    let answer = api
        .call(
            GraphRequest::new(GraphMethod::Post, format!("/{comment_id}/replies"), token)
                .json(json!({"message": text})),
        )
        .await?;
    Ok(Sent {
        message_id: answer.get("id").and_then(Value::as_str).map(str::to_owned),
        recipient_id: None,
    })
}

/// Sends `message` from Instagram account `ig_id`.
pub async fn send_message(
    api: &dyn GraphApi,
    token: &str,
    ig_id: &str,
    recipient: Recipient<'_>,
    message: &Message,
) -> Result<Sent, GraphError> {
    let answer = api
        .call(
            GraphRequest::new(GraphMethod::Post, format!("/{ig_id}/messages"), token)
                .json(body(recipient, message)),
        )
        .await?;
    let field = |name| answer.get(name).and_then(Value::as_str).map(str::to_owned);
    Ok(Sent {
        message_id: field("message_id").map(|id| message_id::canonical(&id)),
        recipient_id: field("recipient_id"),
    })
}

/// Classify rejections without storing Meta's free-form response text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rejection {
    BrokenConnection,
    Throttled,
    Temporary,
    Permanent(&'static str),
}

pub fn rejection(status: u16, code: i64, subcode: Option<i64>) -> Rejection {
    use Rejection::*;
    match (code, subcode) {
        (4 | 17 | 32 | 613 | 80_002 | 80_006, _) => Throttled,
        _ if status == 429 => Throttled,
        _ if (500..600).contains(&status) => Temporary,
        (1 | 2, _) => Temporary,
        (-1, Some(2_534_023)) => Permanent("private reply already used"),
        (551, _) => Permanent("contact blocked the account"),
        (200, Some(1_545_041)) | (10, Some(2_018_108)) => Permanent("contact unavailable"),
        (10, Some(2_534_022 | 2_018_278 | 2_018_065)) => Permanent("messaging window closed"),
        (102 | 190, _) => BrokenConnection,
        (10 | 200..=299, _) => Permanent("not permitted by Instagram"),
        _ => Permanent("rejected by Instagram"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dmchat_content::Button;

    #[test]
    fn plain_text_private_reply() {
        assert_eq!(
            body(Recipient::Comment("c1"), &Message::text("hi")),
            json!({"recipient": {"comment_id": "c1"}, "message": {"text": "hi"}})
        );
    }

    #[test]
    fn buttons_become_a_button_template() {
        let message = Message {
            text: "Here".into(),
            buttons: vec![
                Button::url("Open", "https://example.com"),
                Button {
                    title: "More".into(),
                    action: ButtonAction::Postback {
                        payload: "token".into(),
                    },
                },
            ],
        };
        assert_eq!(
            body(Recipient::Contact("u1"), &message),
            json!({
                "recipient": {"id": "u1"},
                "message": {"attachment": {"type": "template", "payload": {
                    "template_type": "button",
                    "text": "Here",
                    "buttons": [
                        {"type": "web_url", "url": "https://example.com", "title": "Open"},
                        {"type": "postback", "payload": "token", "title": "More"}
                    ]
                }}}
            })
        );
    }
}
