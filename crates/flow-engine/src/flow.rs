//! The flow schema: a graph of steps (nodes keyed by UUID, edges stored on the
//! nodes) and its validator.
//!
//! ```json
//! {
//!   "start": "6f1c…",
//!   "nodes": {
//!     "6f1c…": {
//!       "type": "send_message",
//!       "text": "Here is the link",
//!       "buttons": [{"id": "…", "title": "Open", "type": "url", "url": "https://example.com"}],
//!       "next": null
//!     }
//!   }
//! }
//! ```
//!
//! Extension points, each a new variant plus its arm in [`Node::edges_mut`],
//! [`crate::engine`] and the validator:
//!
//! - questions: an optional `question` on [`SendMessage`] with `on_reply`,
//!   `on_timeout` and `on_skip` edges (a question is part of a message step);
//! - conditions: a `condition` node (e.g. follow status) with one edge per
//!   branch.

use std::collections::{BTreeMap, BTreeSet};

use dmchat_content::{self as content, ContentError};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub type NodeId = Uuid;

/// A plain flow, as stored in a draft or a flow version and run by the engine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Flow {
    /// The first step; `None` for an empty flow (a run ends immediately).
    pub start: Option<NodeId>,
    pub nodes: BTreeMap<NodeId, Node>,
}

/// One step of a flow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Node {
    LikeComment {
        next: Option<NodeId>,
    },
    PublicReply {
        variants: Vec<String>,
        next: Option<NodeId>,
    },
    SendMessage(SendMessage),
}

/// Sends one message, then continues to `next` (or ends the run).
///
/// Buttons never hold the run (ADR-0002): the step continues right away.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SendMessage {
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub buttons: Vec<Button>,
    pub next: Option<NodeId>,
}

/// A button of a message step. Its id is stable across renders and versions,
/// so it can be referenced by tap payloads and Activity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Button<T = String> {
    pub id: Uuid,
    pub title: T,
    #[serde(flatten)]
    pub action: ButtonAction,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ButtonAction {
    /// Opens a web page; the flow is not told.
    Url {
        url: String,
    },
    Postback {
        next: Option<NodeId>,
    },
}

impl Node {
    /// Stable name of the node type, as stored in `step_execution`.
    pub fn kind(&self) -> &'static str {
        match self {
            Node::LikeComment { .. } => "like_comment",
            Node::PublicReply { .. } => "public_reply",
            Node::SendMessage(_) => "send_message",
        }
    }

    /// Every outgoing edge of the node, for validation and rewiring.
    pub fn edges_mut(&mut self) -> Vec<&mut Option<NodeId>> {
        match self {
            Node::LikeComment { next } | Node::PublicReply { next, .. } => vec![next],
            Node::SendMessage(m) => {
                let mut edges = vec![&mut m.next];
                for button in m.buttons.iter_mut() {
                    if let ButtonAction::Postback { next } = &mut button.action {
                        edges.push(next);
                    }
                }
                edges
            }
        }
    }

    pub fn edges(&self) -> Vec<Option<NodeId>> {
        match self {
            Node::LikeComment { next } | Node::PublicReply { next, .. } => vec![*next],
            Node::SendMessage(m) => {
                let mut edges = vec![m.next];
                for button in m.buttons.iter() {
                    if let ButtonAction::Postback { next } = &button.action {
                        edges.push(*next);
                    }
                }
                edges
            }
        }
    }
}

impl SendMessage {
    /// The channel-neutral message this step sends.
    pub fn message(&self, payload: impl Fn(Uuid) -> String) -> content::Message {
        content::Message {
            text: self.text.clone(),
            buttons: self
                .buttons
                .iter()
                .map(|b| match &b.action {
                    ButtonAction::Postback { .. } => content::Button {
                        title: b.title.clone(),
                        action: content::ButtonAction::Postback {
                            payload: payload(b.id),
                        },
                    },
                    ButtonAction::Url { url } => content::Button::url(&b.title, url),
                })
                .collect(),
        }
    }
}

/// The trigger is stored separately from the flow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlowOrigin {
    Comment,
    Other,
}

/// Why a flow cannot run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FlowError {
    /// Comment actions must precede the first message of a comment-started run.
    MisplacedCommentAction(NodeId),
    InvalidPublicReplies(NodeId),
    /// `start` names a node that does not exist.
    MissingStart(NodeId),
    /// An edge of `from` points to a node that does not exist.
    DanglingEdge {
        from: NodeId,
        to: NodeId,
    },
    /// Two buttons of the flow share an id.
    DuplicateButtonId {
        node: NodeId,
        button: Uuid,
    },
    /// A message the channel cannot deliver.
    Content {
        node: NodeId,
        error: ContentError,
    },
}

impl Flow {
    /// Every problem that would make the flow fail at run or send time.
    pub fn validate(&self, origin: FlowOrigin) -> Result<(), Vec<FlowError>> {
        let mut errors = Vec::new();
        if let Some(start) = self.start
            && !self.nodes.contains_key(&start)
        {
            errors.push(FlowError::MissingStart(start));
        }
        // Only the initial chain can act on the triggering comment.
        let mut prefix = BTreeSet::new();
        if origin == FlowOrigin::Comment {
            let mut current = self.start;
            while let Some(id) = current {
                match self.nodes.get(&id) {
                    Some(Node::LikeComment { next } | Node::PublicReply { next, .. })
                        if prefix.insert(id) =>
                    {
                        current = *next
                    }
                    _ => break,
                }
            }
        }
        // A back edge from a message would run a prefix action again.
        for node in self.nodes.values() {
            if matches!(node, Node::SendMessage(_)) {
                for next in node.edges().into_iter().flatten() {
                    prefix.remove(&next);
                }
            }
        }

        let mut button_ids = BTreeSet::new();
        for (id, node) in &self.nodes {
            for to in node.edges().into_iter().flatten() {
                if !self.nodes.contains_key(&to) {
                    errors.push(FlowError::DanglingEdge { from: *id, to });
                }
            }
            if matches!(node, Node::LikeComment { .. } | Node::PublicReply { .. })
                && !prefix.contains(id)
            {
                errors.push(FlowError::MisplacedCommentAction(*id));
            }
            match node {
                Node::LikeComment { .. } => {}
                Node::PublicReply { variants, .. } => {
                    if !(1..=3).contains(&variants.len())
                        || variants
                            .iter()
                            .any(|v| content::validate_instagram_public_reply(v).is_err())
                    {
                        errors.push(FlowError::InvalidPublicReplies(*id));
                    }
                }
                Node::SendMessage(m) => {
                    for button in &m.buttons {
                        if !button_ids.insert(button.id) {
                            errors.push(FlowError::DuplicateButtonId {
                                node: *id,
                                button: button.id,
                            });
                        }
                    }
                    if let Err(found) = content::validate_instagram(&m.message(|_| String::new())) {
                        errors.extend(
                            found
                                .into_iter()
                                .map(|error| FlowError::Content { node: *id, error }),
                        );
                    }
                }
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dmchat_content::{Field, Violation};
    use serde_json::json;

    fn id(n: u128) -> Uuid {
        Uuid::from_u128(n)
    }

    #[test]
    fn comment_actions_only_belong_before_the_first_message_of_a_comment_run() {
        let mut flow = Flow {
            start: Some(id(1)),
            nodes: BTreeMap::from([
                (id(1), Node::LikeComment { next: Some(id(2)) }),
                (
                    id(2),
                    Node::PublicReply {
                        variants: vec!["Sent".into()],
                        next: Some(id(3)),
                    },
                ),
                (
                    id(3),
                    Node::SendMessage(SendMessage {
                        text: "Hi".into(),
                        buttons: vec![],
                        next: None,
                    }),
                ),
            ]),
        };
        assert_eq!(flow.validate(FlowOrigin::Comment), Ok(()));
        let misplaced = |n| FlowError::MisplacedCommentAction(id(n));
        assert_eq!(
            flow.validate(FlowOrigin::Other),
            Err(vec![misplaced(1), misplaced(2)])
        );
        flow.start = Some(id(2));
        assert_eq!(flow.validate(FlowOrigin::Comment), Err(vec![misplaced(1)]));
        let Node::SendMessage(message) = flow.nodes.get_mut(&id(3)).unwrap() else {
            unreachable!()
        };
        message.next = Some(id(1));
        flow.start = Some(id(3));
        assert_eq!(
            flow.validate(FlowOrigin::Comment),
            Err(vec![misplaced(1), misplaced(2)])
        );
        flow.start = Some(id(1));
        assert_eq!(flow.validate(FlowOrigin::Comment), Err(vec![misplaced(1)]));
    }

    #[test]
    fn round_trips_through_json() {
        let json = json!({
            "start": id(1),
            "nodes": {
                id(1).to_string(): {
                    "type": "send_message",
                    "text": "Here",
                    "buttons": [{"id": id(9), "title": "Open", "type": "url", "url": "https://example.com"}],
                    "next": null
                }
            }
        });
        let flow: Flow = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(serde_json::to_value(&flow).unwrap(), json);
        assert_eq!(flow.validate(crate::FlowOrigin::Comment), Ok(()));
    }

    #[test]
    fn reports_dangling_edges_missing_start_duplicates_and_content() {
        let button = Button {
            id: id(9),
            title: "Open".into(),
            action: ButtonAction::Url {
                url: "http://example.com".into(),
            },
        };
        let flow = Flow {
            start: Some(id(5)),
            nodes: BTreeMap::from([
                (
                    id(1),
                    Node::SendMessage(SendMessage {
                        text: "a".into(),
                        buttons: vec![button.clone()],
                        next: Some(id(7)),
                    }),
                ),
                (
                    id(2),
                    Node::SendMessage(SendMessage {
                        text: "b".into(),
                        buttons: vec![Button {
                            action: ButtonAction::Url {
                                url: "https://example.com".into(),
                            },
                            ..button
                        }],
                        next: None,
                    }),
                ),
            ]),
        };
        assert_eq!(
            flow.validate(crate::FlowOrigin::Comment),
            Err(vec![
                FlowError::MissingStart(id(5)),
                FlowError::DanglingEdge {
                    from: id(1),
                    to: id(7)
                },
                FlowError::Content {
                    node: id(1),
                    error: ContentError {
                        field: Field::ButtonUrl(0),
                        violation: Violation::InvalidUrl
                    }
                },
                FlowError::DuplicateButtonId {
                    node: id(2),
                    button: id(9)
                },
            ])
        );
    }
}
