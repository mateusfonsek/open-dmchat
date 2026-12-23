//! Splitting an Instagram webhook delivery into per-account entries.
//!
//! A delivery looks like `{"object":"instagram","entry":[{"id":"<IG_ID>",
//! "time":..., "changes":[...]} | {"id":..., "messaging":[...]}]}`. Meta may
//! batch entries for several Instagram accounts in one delivery.

use dmchat_channel_sdk::{ButtonTapped, ChannelEvent, CommentCreated, MessageEchoed, WebhookEntry};
use serde_json::Value;

use crate::message_id::canonical;

/// The `object` value of Instagram deliveries.
pub const OBJECT: &str = "instagram";

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum WebhookParseError {
    #[error("unsupported webhook object {0:?}")]
    UnsupportedObject(Option<String>),
    #[error("webhook delivery has no entry array")]
    MissingEntries,
    #[error("webhook entry {0} has no id")]
    MissingEntryId(usize),
}

/// Splits a delivery into its entries, keyed by Instagram account id.
///
/// The envelope is validated once (`Err` when it is not an Instagram
/// delivery). Each entry is then parsed on its own, so a malformed entry is
/// reported in place and never hides its valid siblings.
pub fn entries(
    delivery: &Value,
) -> Result<Vec<Result<WebhookEntry, WebhookParseError>>, WebhookParseError> {
    let object = delivery.get("object").and_then(Value::as_str);
    if object != Some(OBJECT) {
        return Err(WebhookParseError::UnsupportedObject(
            object.map(str::to_owned),
        ));
    }
    let entries = delivery
        .get("entry")
        .and_then(Value::as_array)
        .ok_or(WebhookParseError::MissingEntries)?;
    Ok(entries
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            // Ids are strings in practice; accept numbers defensively.
            let id = match entry.get("id") {
                Some(Value::String(id)) if !id.is_empty() => id.clone(),
                Some(Value::Number(id)) => id.to_string(),
                _ => return Err(WebhookParseError::MissingEntryId(index)),
            };
            Ok(WebhookEntry {
                channel_account_id: id,
                body: entry.clone(),
            })
        })
        .collect())
}

/// A change or messaging item of an entry that could not be understood.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum EventParseError {
    #[error("comment change {0} lacks {1}")]
    MalformedComment(usize, &'static str),
    #[error("messaging item {0} lacks {1}")]
    MalformedMessaging(usize, &'static str),
}

/// Parses the events of one entry. Items DMChat does not handle yet are
/// skipped; malformed items are reported in place.
///
/// Comments arrive as `changes[] {field: "comments", value: {id, text,
/// from: {id, username}, media: {id}, parent_id?}}`; the comment id may also
/// be named `comment_id`, so both are accepted.
///
/// Echoes arrive as `messaging[] {sender: {id: <IG_ID>}, recipient: {id:
/// <IGSID>}, message: {mid, is_echo: true, text?, attachments?}}`. Other
/// messages are handled only if they carry a postback or quick reply.
pub fn events(entry: &WebhookEntry) -> Vec<Result<ChannelEvent, EventParseError>> {
    let changes = entry.body.get("changes").and_then(Value::as_array);
    let comments = changes
        .into_iter()
        .flatten()
        .enumerate()
        .filter(|(_, change)| change.get("field").and_then(Value::as_str) == Some("comments"))
        .map(|(index, change)| comment(index, change.get("value").unwrap_or(&Value::Null)));
    let messaging = entry.body.get("messaging").and_then(Value::as_array);
    let messages = messaging
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(index, item)| {
            let message = &item["message"];
            if message["is_echo"] == true {
                return Some(echo(index, item));
            }
            let (source, body) = if let Some(postback) = item.get("postback") {
                (postback, postback)
            } else {
                (message, message.get("quick_reply")?)
            };
            Some(tap(index, item, source, body))
        });
    comments.chain(messages).collect()
}

fn tap(
    index: usize,
    item: &Value,
    source: &Value,
    body: &Value,
) -> Result<ChannelEvent, EventParseError> {
    let missing = |what| EventParseError::MalformedMessaging(index, what);
    Ok(ChannelEvent::ButtonTapped(ButtonTapped {
        from_id: id_of(item["sender"].get("id")).ok_or(missing("sender.id"))?,
        mid: canonical(&id_of(source.get("mid")).ok_or(missing("mid"))?),
        payload: body["payload"]
            .as_str()
            .ok_or(missing("payload"))?
            .to_owned(),
    }))
}

fn echo(index: usize, item: &Value) -> Result<ChannelEvent, EventParseError> {
    let missing = |what| EventParseError::MalformedMessaging(index, what);
    let message = &item["message"];
    Ok(ChannelEvent::MessageEchoed(MessageEchoed {
        mid: canonical(&id_of(message.get("mid")).ok_or(missing("message.mid"))?),
        to_id: id_of(item.get("recipient").and_then(|r| r.get("id")))
            .ok_or(missing("recipient.id"))?,
    }))
}

fn id_of(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn comment(index: usize, value: &Value) -> Result<ChannelEvent, EventParseError> {
    let missing = |what| EventParseError::MalformedComment(index, what);
    let comment_id = id_of(value.get("id"))
        .or_else(|| id_of(value.get("comment_id")))
        .ok_or(missing("an id"))?;
    let from = value.get("from").ok_or(missing("from"))?;
    Ok(ChannelEvent::CommentCreated(CommentCreated {
        comment_id,
        media_id: id_of(value.get("media").and_then(|m| m.get("id"))).ok_or(missing("media.id"))?,
        text: value
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        from_id: id_of(from.get("id")).ok_or(missing("from.id"))?,
        from_username: from
            .get("username")
            .and_then(Value::as_str)
            .map(str::to_owned),
        parent_id: id_of(value.get("parent_id")),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn entry(changes: Value) -> WebhookEntry {
        WebhookEntry {
            channel_account_id: "1000".into(),
            body: json!({"id": "1000", "time": 1, "changes": changes}),
        }
    }

    #[test]
    fn parses_root_comments_and_replies() {
        let parsed = events(&entry(json!([
            {"field": "comments", "value": {
                "id": "c1", "text": "Link!", "from": {"id": "u1", "username": "someone"},
                "media": {"id": "m1", "media_product_type": "FEED"}}},
            {"field": "comments", "value": {
                "comment_id": "c2", "text": "link", "from": {"id": "u1"},
                "media": {"id": "m1"}, "parent_id": "c1"}},
            {"field": "mentions", "value": {}}
        ])));
        assert_eq!(
            parsed,
            [
                Ok(ChannelEvent::CommentCreated(CommentCreated {
                    comment_id: "c1".into(),
                    media_id: "m1".into(),
                    text: "Link!".into(),
                    from_id: "u1".into(),
                    from_username: Some("someone".into()),
                    parent_id: None,
                })),
                Ok(ChannelEvent::CommentCreated(CommentCreated {
                    comment_id: "c2".into(),
                    media_id: "m1".into(),
                    text: "link".into(),
                    from_id: "u1".into(),
                    from_username: None,
                    parent_id: Some("c1".into()),
                })),
            ]
        );
    }

    #[test]
    fn reports_malformed_comments_without_hiding_others() {
        let parsed = events(&entry(json!([
            {"field": "comments", "value": {"text": "x", "from": {"id": "u1"}, "media": {"id": "m1"}}},
            {"field": "comments", "value": {"id": "c3", "text": "x", "from": {"id": "u1"}}}
        ])));
        assert_eq!(
            parsed,
            [
                Err(EventParseError::MalformedComment(0, "an id")),
                Err(EventParseError::MalformedComment(1, "media.id")),
            ]
        );
        assert!(
            events(&WebhookEntry {
                channel_account_id: "1".into(),
                body: json!({"messaging": []})
            })
            .is_empty()
        );
    }

    #[test]
    fn parses_echoes_and_skips_other_messaging_items() {
        let parsed = events(&WebhookEntry {
            channel_account_id: "1000".into(),
            body: json!({"id": "1000", "time": 1, "messaging": [
                {"sender": {"id": "1000"}, "recipient": {"id": "u1"}, "timestamp": 1,
                 "message": {"mid": "e1", "is_echo": true, "text": "hi"}},
                {"sender": {"id": "1000"}, "recipient": {"id": "u1"}, "timestamp": 1,
                 "message": {"mid": "e2", "is_echo": true, "attachments": [{"type": "template"}]}},
                {"sender": {"id": "u1"}, "recipient": {"id": "1000"}, "timestamp": 1,
                 "message": {"mid": "m1", "text": "hello"}},
                {"sender": {"id": "u1"}, "recipient": {"id": "1000"}, "timestamp": 1,
                 "read": {"mid": "e1"}},
                {"sender": {"id": "1000"}, "timestamp": 1,
                 "message": {"mid": "e3", "is_echo": true}}
            ]}),
        });
        assert_eq!(
            parsed,
            [
                Ok(ChannelEvent::MessageEchoed(MessageEchoed {
                    mid: "e1".into(),
                    to_id: "u1".into(),
                })),
                Ok(ChannelEvent::MessageEchoed(MessageEchoed {
                    mid: "e2".into(),
                    to_id: "u1".into(),
                })),
                Err(EventParseError::MalformedMessaging(4, "recipient.id")),
            ]
        );
    }

    #[test]
    fn splits_a_batched_delivery_by_account() {
        let delivery = json!({
            "object": "instagram",
            "entry": [
                {"id": "1000", "time": 1, "changes": []},
                {"id": 2000, "time": 2, "messaging": []}
            ]
        });
        let ids: Vec<_> = entries(&delivery)
            .unwrap()
            .into_iter()
            .map(|e| e.unwrap().channel_account_id)
            .collect();
        assert_eq!(ids, ["1000", "2000"]);
    }

    #[test]
    fn rejects_other_objects_and_malformed_deliveries() {
        assert_eq!(
            entries(&json!({"object": "page", "entry": []})),
            Err(WebhookParseError::UnsupportedObject(Some("page".into())))
        );
        assert_eq!(
            entries(&json!({"object": "instagram"})),
            Err(WebhookParseError::MissingEntries)
        );
    }

    #[test]
    fn a_malformed_entry_does_not_hide_its_siblings() {
        let parsed = entries(&json!({
            "object": "instagram",
            "entry": [{"id": "1000", "time": 1}, {"time": 2}, {"id": "", "time": 3}]
        }))
        .unwrap();
        assert_eq!(parsed[0].as_ref().unwrap().channel_account_id, "1000");
        assert_eq!(parsed[1], Err(WebhookParseError::MissingEntryId(1)));
        assert_eq!(parsed[2], Err(WebhookParseError::MissingEntryId(2)));
    }
}
