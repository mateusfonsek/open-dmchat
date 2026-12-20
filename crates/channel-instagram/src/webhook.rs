//! Splitting an Instagram webhook delivery into per-account entries.
//!
//! A delivery looks like `{"object":"instagram","entry":[{"id":"<IG_ID>",
//! "time":..., "changes":[...]} | {"id":..., "messaging":[...]}]}`. Meta may
//! batch entries for several Instagram accounts in one delivery.

use dmchat_channel_sdk::WebhookEntry;
use serde_json::Value;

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
pub fn entries(delivery: &Value) -> Result<Vec<WebhookEntry>, WebhookParseError> {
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
    entries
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
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
            .map(|e| e.channel_account_id)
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
        assert_eq!(
            entries(&json!({"object": "instagram", "entry": [{"time": 1}]})),
            Err(WebhookParseError::MissingEntryId(0))
        );
    }
}
