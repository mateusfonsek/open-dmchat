//! What Instagram tells about a contact (User Profile API).

use serde_json::Value;

use crate::graph::{GraphApi, GraphError, GraphMethod, GraphRequest};

/// Meta's "user consent is required to access user profile": the contact has
/// not interacted with the account in a way that reveals their profile yet
/// (e.g. they only commented).
pub const NO_CONSENT: i64 = 230;

/// Whether contact `igsid` follows the Instagram account the token acts for:
/// `Some(true)` / `Some(false)`, or `None` when Instagram does not tell
/// (no consent yet, code 230, or the field is missing). Always asked live:
/// the answer is never cached.
pub async fn follows_account(
    api: &dyn GraphApi,
    token: &str,
    igsid: &str,
) -> Result<Option<bool>, GraphError> {
    let answer = api
        .call(
            GraphRequest::new(GraphMethod::Get, format!("/{igsid}"), token)
                .query("fields", "is_user_follow_business"),
        )
        .await;
    match answer {
        Ok(body) => Ok(body.get("is_user_follow_business").and_then(Value::as_bool)),
        Err(GraphError::Api { code, .. }) if code == NO_CONSENT => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use async_trait::async_trait;
    use serde_json::json;

    use super::*;

    struct Scripted(
        Mutex<Vec<Result<Value, GraphError>>>,
        Mutex<Vec<GraphRequest>>,
    );

    #[async_trait]
    impl GraphApi for Scripted {
        async fn call(&self, request: GraphRequest) -> Result<Value, GraphError> {
            self.1.lock().unwrap().push(request);
            self.0.lock().unwrap().remove(0)
        }
    }

    fn api_error(code: i64) -> GraphError {
        GraphError::Api {
            usage: Default::default(),
            http_status: 400,
            code,
            subcode: None,
            message: String::new(),
        }
    }

    #[tokio::test]
    async fn maps_the_answer_and_the_consent_error() {
        let api = Scripted(
            Mutex::new(vec![
                Ok(json!({"is_user_follow_business": true, "id": "1"})),
                Ok(json!({"is_user_follow_business": false, "id": "1"})),
                Ok(json!({"id": "1"})),
                Err(api_error(NO_CONSENT)),
                Err(api_error(190)),
            ]),
            Mutex::new(Vec::new()),
        );
        for expected in [Ok(Some(true)), Ok(Some(false)), Ok(None), Ok(None)] {
            assert_eq!(follows_account(&api, "t", "1").await, expected);
        }
        assert_eq!(follows_account(&api, "t", "1").await, Err(api_error(190)));
        let calls = api.1.lock().unwrap();
        assert_eq!(calls[0].method, GraphMethod::Get);
        assert_eq!(calls[0].path, "/1");
        assert_eq!(
            calls[0].query,
            [("fields".to_owned(), "is_user_follow_business".to_owned())]
        );
    }
}
