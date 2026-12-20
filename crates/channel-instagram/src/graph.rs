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
#[derive(Debug, Clone, PartialEq)]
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

/// A failed Graph API call.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GraphError {
    /// Meta answered with its error envelope
    /// (`{"error":{"message","type","code","error_subcode"}}`).
    #[error("graph error {code} (subcode {subcode:?}, http {http_status}): {message}")]
    Api {
        http_status: u16,
        code: i64,
        subcode: Option<i64>,
        message: String,
    },
    /// The call did not produce a Meta answer (network, timeout, bad body).
    #[error("graph transport error: {0}")]
    Transport(String),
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
            http: reqwest::Client::new(),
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
            .bearer_auth(&request.access_token)
            .query(&request.query);
        if let Some(body) = &request.body {
            builder = builder.json(body);
        }
        let response = builder
            .send()
            .await
            .map_err(|e| GraphError::Transport(e.to_string()))?;
        let status = response.status();
        let body: Value = response
            .json()
            .await
            .map_err(|e| GraphError::Transport(e.to_string()))?;
        if status.is_success() {
            return Ok(body);
        }
        match serde_json::from_value::<ErrorEnvelope>(body) {
            Ok(ErrorEnvelope { error }) => Err(GraphError::Api {
                http_status: status.as_u16(),
                code: error.code,
                subcode: error.error_subcode,
                message: error.message,
            }),
            Err(_) => Err(GraphError::Transport(format!(
                "unexpected http {status} without a Graph error body"
            ))),
        }
    }
}
