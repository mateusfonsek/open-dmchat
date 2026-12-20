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

/// The `entry[]` item of a comment, for building batched deliveries.
pub fn comment_entry(ig_account_id: &str, comment_id: &str, text: &str) -> Value {
    json!({
        "id": ig_account_id,
        "time": 1_893_456_000,
        "changes": [{
            "field": "comments",
            "value": {
                "id": comment_id,
                "text": text,
                "from": { "id": "9000000000000001", "username": "contact_one" },
                "media": { "id": "8000000000000001", "media_product_type": "FEED" }
            }
        }]
    })
}
