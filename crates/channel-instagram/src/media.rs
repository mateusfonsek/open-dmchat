//! The account's recent posts, for the post picker:
//! `GET /<IG_ID>/media?fields=...`.

use serde::{Deserialize, Serialize};

use crate::graph::{GraphApi, GraphError, GraphMethod, GraphRequest};

pub const FIELDS: &str =
    "id,caption,media_type,media_product_type,thumbnail_url,media_url,permalink,timestamp";

/// One post. Every field but `id` may be missing (e.g. no caption; videos
/// have a `thumbnail_url`, images only a `media_url`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Media {
    pub id: String,
    pub caption: Option<String>,
    pub media_type: Option<String>,
    pub media_product_type: Option<String>,
    pub thumbnail_url: Option<String>,
    pub media_url: Option<String>,
    pub permalink: Option<String>,
    pub timestamp: Option<String>,
}

#[derive(Deserialize)]
struct Page {
    #[serde(default)]
    data: Vec<Media>,
}

/// The `limit` most recent posts of Instagram account `ig_id`, newest first.
pub async fn recent(
    api: &dyn GraphApi,
    token: &str,
    ig_id: &str,
    limit: u32,
) -> Result<Vec<Media>, GraphError> {
    let answer = api
        .call(
            GraphRequest::new(GraphMethod::Get, format!("/{ig_id}/media"), token)
                .query("fields", FIELDS)
                .query("limit", limit.to_string()),
        )
        .await?;
    serde_json::from_value::<Page>(answer)
        .map(|page| page.data)
        .map_err(|_| GraphError::Transport("unexpected media list".into()))
}
