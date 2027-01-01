//! Graph API transport.
//!
//! Every call DMChat makes to Meta goes through [`GraphApi::call`] as a
//! [`GraphRequest`]. Typed operations (send a message, private reply, like,
//! follow status, ...) are thin functions that build a request and parse the
//! response, so the whole surface can be replaced in tests by a fake that
//! records requests and returns scripted responses or errors (see the
//! `dmchat-test-support` crate). CI never calls Meta.

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::Value;

/// Base URL of the Graph API used with Unified Login (ADR-0007).
pub const DEFAULT_BASE_URL: &str = "https://graph.facebook.com/v27.0";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GraphMethod {
    Get,
    Post,
    Delete,
}

/// One Graph API call.
///
/// `Debug` redacts the access token, query values and body: they may hold
/// credentials or personal data and must never reach logs or `last_error`.
#[derive(Clone, PartialEq)]
pub struct GraphRequest {
    pub method: GraphMethod,
    /// Path relative to the versioned base URL, starting with `/`
    /// (e.g. `/<IG_ID>/messages`).
    pub path: String,
    pub query: Vec<(String, String)>,
    /// JSON body, for `POST` calls.
    pub body: Option<Value>,
    /// Access token of the Business connection; sent as a bearer token.
    pub access_token: String,
}

impl std::fmt::Debug for GraphRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let query_keys: Vec<&str> = self.query.iter().map(|(k, _)| k.as_str()).collect();
        f.debug_struct("GraphRequest")
            .field("method", &self.method)
            .field("path", &self.path)
            .field("query_keys", &query_keys)
            .field("body", &self.body.as_ref().map(|_| "<redacted>"))
            .field("access_token", &"<redacted>")
            .finish()
    }
}

impl GraphRequest {
    pub fn new(
        method: GraphMethod,
        path: impl Into<String>,
        access_token: impl Into<String>,
    ) -> Self {
        Self {
            method,
            path: path.into(),
            query: Vec::new(),
            body: None,
            access_token: access_token.into(),
        }
    }

    pub fn query(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.query.push((key.into(), value.into()));
        self
    }

    pub fn json(mut self, body: Value) -> Self {
        self.body = Some(body);
        self
    }
}

/// Numeric usage data only. Business IDs from the header must never reach logs.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct GraphUsage {
    pub regain_minutes: Option<u64>,
    pub app: Option<AppUsage>,
}

/// X-App-Usage reports percentages, not a retry time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct AppUsage {
    pub call_count: u64,
    pub total_cputime: u64,
    pub total_time: u64,
}

impl GraphUsage {
    fn from_headers(headers: &reqwest::header::HeaderMap) -> Self {
        // Each business maps to an array of use cases. Wait for the longest
        // reported limit if several windows are active.
        let regain_minutes = headers
            .get("x-business-use-case-usage")
            .and_then(|h| serde_json::from_slice::<Value>(h.as_bytes()).ok())
            .and_then(|usage| {
                usage
                    .as_object()?
                    .values()
                    .filter_map(Value::as_array)
                    .flatten()
                    .filter_map(|entry| entry.get("estimated_time_to_regain_access")?.as_u64())
                    .filter(|minutes| *minutes > 0)
                    .max()
            });
        let app = headers
            .get("x-app-usage")
            .and_then(|h| serde_json::from_slice(h.as_bytes()).ok());
        Self {
            regain_minutes,
            app,
        }
    }
}

/// A failed Graph API call.
#[derive(Clone, PartialEq, Eq, thiserror::Error)]
pub enum GraphError {
    /// Meta answered with its error envelope
    /// (`{"error":{"message","type","code","error_subcode"}}`).
    ///
    /// Neither `Display` nor `Debug` includes `message`: Meta may name people or
    /// echo values in it, and errors end up in logs and in stored job errors.
    #[error("graph error {code} (subcode {subcode:?}, http {http_status})")]
    Api {
        http_status: u16,
        code: i64,
        subcode: Option<i64>,
        message: String,
        usage: GraphUsage,
    },
    /// Request construction or connection setup failed before transmission.
    #[error("graph request was not sent")]
    NotSent,
    /// The call did not produce a Meta answer (network, timeout, bad body).
    /// The message never contains the URL, query or token.
    #[error("graph transport error: {0}")]
    Transport(String),
}

impl std::fmt::Debug for GraphError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "GraphError({self})")
    }
}

/// The seam between DMChat and Meta's Graph API.
#[async_trait]
pub trait GraphApi: Send + Sync {
    /// Performs the call and returns the JSON body of a successful answer.
    async fn call(&self, request: GraphRequest) -> Result<Value, GraphError>;
}

/// [`GraphApi`] over HTTPS.
#[derive(Debug, Clone)]
pub struct HttpGraphApi {
    http: reqwest::Client,
    base_url: String,
}

impl HttpGraphApi {
    pub fn new(base_url: impl Into<String>) -> Self {
        Self {
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(30))
                .build()
                .expect("Graph HTTP client"),
            base_url: base_url.into().trim_end_matches('/').to_owned(),
        }
    }
}

impl Default for HttpGraphApi {
    fn default() -> Self {
        Self::new(DEFAULT_BASE_URL)
    }
}

#[derive(Deserialize)]
struct ErrorEnvelope {
    error: ErrorBody,
}

#[derive(Deserialize)]
struct ErrorBody {
    #[serde(default)]
    message: String,
    code: i64,
    error_subcode: Option<i64>,
}

/// Describes a transport failure without the request URL, whose query may
/// carry sensitive values.
fn transport_error(error: reqwest::Error) -> GraphError {
    if error.is_connect() || error.is_builder() {
        GraphError::NotSent
    } else {
        GraphError::Transport(error.without_url().to_string())
    }
}

#[async_trait]
impl GraphApi for HttpGraphApi {
    async fn call(&self, request: GraphRequest) -> Result<Value, GraphError> {
        let method = match request.method {
            GraphMethod::Get => reqwest::Method::GET,
            GraphMethod::Post => reqwest::Method::POST,
            GraphMethod::Delete => reqwest::Method::DELETE,
        };
        let mut builder = self
            .http
            .request(method, format!("{}{}", self.base_url, request.path))
            .query(&request.query);
        if !request.access_token.is_empty() {
            builder = builder.bearer_auth(&request.access_token);
        }
        if let Some(body) = &request.body {
            builder = builder.json(body);
        }
        let response = builder.send().await.map_err(transport_error)?;
        let status = response.status();
        if status.is_success() {
            return response.json().await.map_err(transport_error);
        }
        let usage = GraphUsage::from_headers(response.headers());
        let body = response.json::<Value>().await;
        match body
            .ok()
            .and_then(|body| serde_json::from_value::<ErrorEnvelope>(body).ok())
        {
            Some(ErrorEnvelope { error }) => Err(GraphError::Api {
                usage,
                http_status: status.as_u16(),
                code: error.code,
                subcode: error.error_subcode,
                message: error.message,
            }),
            // Gateways may return HTML or an empty body on overload.
            None if status.is_server_error() || status.as_u16() == 429 => Err(GraphError::Api {
                usage,
                http_status: status.as_u16(),
                code: 0,
                subcode: None,
                message: String::new(),
            }),
            None => Err(GraphError::Transport(format!(
                "unexpected http {status} without a Graph error body"
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SENTINEL: &str = "SENTINEL-SECRET-VALUE";

    fn request() -> GraphRequest {
        GraphRequest::new(GraphMethod::Post, "/1000/messages", SENTINEL)
            .query("appsecret_proof", SENTINEL)
            .json(serde_json::json!({ "text": SENTINEL }))
    }

    #[test]
    fn debug_output_redacts_token_query_values_and_body() {
        let debug = format!("{:?}", request());
        assert!(!debug.contains(SENTINEL), "{debug}");
        assert!(debug.contains("/1000/messages"));
        assert!(debug.contains("appsecret_proof"));
    }

    #[test]
    fn errors_name_the_codes_but_never_repeat_the_text() {
        let error = GraphError::Api {
            http_status: 400,
            code: 100,
            subcode: Some(33),
            message: SENTINEL.into(),
            usage: GraphUsage::default(),
        };
        for text in [error.to_string(), format!("{error:?}")] {
            assert!(!text.contains(SENTINEL), "{text}");
            for part in ["100", "33", "400"] {
                assert!(text.contains(part), "{text}");
            }
        }
    }

    #[tokio::test]
    async fn transport_errors_do_not_include_the_url_query_or_token() {
        // Nothing listens on port 1: the connection is refused.
        let api = HttpGraphApi::new(format!("http://127.0.0.1:1/{SENTINEL}"));
        let error = api.call(request()).await.unwrap_err();
        assert!(matches!(error, GraphError::NotSent), "{error:?}");
        assert!(!error.to_string().contains(SENTINEL), "{error}");
        assert!(!format!("{error:?}").contains(SENTINEL), "{error:?}");
    }
}
