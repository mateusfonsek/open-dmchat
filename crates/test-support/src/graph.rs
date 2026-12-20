use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex},
};

use async_trait::async_trait;
use dmchat_channel_instagram::graph::{GraphApi, GraphError, GraphMethod, GraphRequest};
use serde_json::{Value, json};

type Reply = Result<Value, GraphError>;

/// A fake Graph API: records every request and answers with scripted
/// responses. Clones share the same state.
///
/// Responses are scripted per method and path and consumed in order. A call
/// with nothing scripted answers `{}`.
#[derive(Debug, Clone, Default)]
pub struct FakeGraph(Arc<Mutex<Inner>>);

#[derive(Debug, Default)]
struct Inner {
    calls: Vec<GraphRequest>,
    scripted: HashMap<(GraphMethod, String), VecDeque<Reply>>,
}

impl FakeGraph {
    pub fn new() -> Self {
        Self::default()
    }

    /// Answers the next `method path` call with `body`.
    pub fn respond(&self, method: GraphMethod, path: &str, body: Value) -> &Self {
        self.script(method, path, Ok(body))
    }

    /// Fails the next `method path` call with `error` (see [`graph_error`]).
    pub fn fail(&self, method: GraphMethod, path: &str, error: GraphError) -> &Self {
        self.script(method, path, Err(error))
    }

    fn script(&self, method: GraphMethod, path: &str, reply: Reply) -> &Self {
        self.0
            .lock()
            .unwrap()
            .scripted
            .entry((method, path.to_owned()))
            .or_default()
            .push_back(reply);
        self
    }

    /// Every request received, in order.
    pub fn calls(&self) -> Vec<GraphRequest> {
        self.0.lock().unwrap().calls.clone()
    }

    /// Requests received for `method path`, in order.
    pub fn calls_to(&self, method: GraphMethod, path: &str) -> Vec<GraphRequest> {
        self.calls()
            .into_iter()
            .filter(|c| c.method == method && c.path == path)
            .collect()
    }
}

#[async_trait]
impl GraphApi for FakeGraph {
    async fn call(&self, request: GraphRequest) -> Result<Value, GraphError> {
        let mut inner = self.0.lock().unwrap();
        let reply = inner
            .scripted
            .get_mut(&(request.method, request.path.clone()))
            .and_then(VecDeque::pop_front);
        inner.calls.push(request);
        reply.unwrap_or_else(|| Ok(json!({})))
    }
}

/// A Meta error answer, e.g. `graph_error(230, None)` (no consent for the
/// user profile) or `graph_error(10, Some(2534023))` (private reply used).
pub fn graph_error(code: i64, subcode: Option<i64>) -> GraphError {
    GraphError::Api {
        http_status: 400,
        code,
        subcode,
        message: format!("synthetic graph error {code}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn records_calls_and_replays_scripted_answers_in_order() {
        let graph = FakeGraph::new();
        graph
            .respond(
                GraphMethod::Post,
                "/1000/messages",
                json!({"message_id": "m1"}),
            )
            .fail(GraphMethod::Post, "/1000/messages", graph_error(4, None));
        let send = || {
            GraphRequest::new(GraphMethod::Post, "/1000/messages", "token")
                .json(json!({"text": "hi"}))
        };

        assert_eq!(graph.call(send()).await, Ok(json!({"message_id": "m1"})));
        assert_eq!(graph.call(send()).await, Err(graph_error(4, None)));
        assert_eq!(graph.call(send()).await, Ok(json!({})));
        assert_eq!(graph.calls_to(GraphMethod::Post, "/1000/messages").len(), 3);
        assert!(
            graph
                .calls_to(GraphMethod::Get, "/1000/messages")
                .is_empty()
        );
    }
}
