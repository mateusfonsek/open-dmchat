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
//! - facts and operators of a [`Condition`]: a new [`Predicate`] variant
//!   (with its own operator type) or a new operator variant, plus a field of
//!   [`Facts`] for its value. Existing flows keep their shape.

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
    Condition(Condition),
}

/// Branches on facts about the contact: an ordered if / else-if chain of
/// `rules` (the first whose predicate holds wins), then `else`.
///
/// ```json
/// {
///   "type": "condition",
///   "rules": [
///     {"when": {"fact": "follow_status", "operator": "is", "value": "yes"}, "next": "…"}
///   ],
///   "else": "…",
///   "visit_limit": {"max_visits": 3, "next": "…"}
/// }
/// ```
///
/// Facts are looked up live by the runtime each time the condition is
/// evaluated (see [`crate::engine`]); they are never stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Condition {
    pub rules: Vec<Rule>,
    /// Where the run continues when no rule holds.
    #[serde(rename = "else")]
    pub otherwise: Option<NodeId>,
    /// Caps how often one contact's runs evaluate this condition, so a loop
    /// through it (e.g. "ask to follow" → tap → check again) always ends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visit_limit: Option<VisitLimit>,
}

/// One branch of a [`Condition`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    pub when: Predicate,
    pub next: Option<NodeId>,
}

/// A test on one fact. Each fact has its own operators and value type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "fact", rename_all = "snake_case")]
pub enum Predicate {
    FollowStatus {
        operator: Operator,
        value: FollowStatus,
    },
}

/// Comparison of a fact with a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Operator {
    Is,
    IsNot,
}

/// Whether the contact follows the channel account. `Unknown` when the
/// channel does not tell (e.g. before the contact interacted with it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FollowStatus {
    Yes,
    No,
    Unknown,
}

/// A fact a condition reads, looked up by the runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fact {
    FollowStatus,
}

/// Values of looked-up facts; `None` when not looked up.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Facts {
    pub follow_status: Option<FollowStatus>,
}

/// After `max_visits` evaluations, the next visit goes to `next` without
/// evaluating the rules.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VisitLimit {
    #[serde(default = "default_max_visits")]
    pub max_visits: u32,
    pub next: Option<NodeId>,
}

/// Default of [`VisitLimit::max_visits`].
pub const DEFAULT_MAX_VISITS: u32 = 3;

fn default_max_visits() -> u32 {
    DEFAULT_MAX_VISITS
}

impl Predicate {
    pub fn fact(&self) -> Fact {
        match self {
            Predicate::FollowStatus { .. } => Fact::FollowStatus,
        }
    }

    /// Whether the predicate holds; `None` when its fact is missing.
    pub fn holds(&self, facts: &Facts) -> Option<bool> {
        match self {
            Predicate::FollowStatus { operator, value } => {
                let actual = facts.follow_status?;
                Some(match operator {
                    Operator::Is => actual == *value,
                    Operator::IsNot => actual != *value,
                })
            }
        }
    }
}

impl Condition {
    /// The facts the rules read, each once, in a stable order.
    pub fn facts(&self) -> Vec<Fact> {
        let facts: BTreeSet<Fact> = self.rules.iter().map(|r| r.when.fact()).collect();
        facts.into_iter().collect()
    }

    /// Where the run continues; `None` when a fact the rules read is missing.
    pub fn evaluate(&self, facts: &Facts) -> Option<Option<NodeId>> {
        for rule in &self.rules {
            if rule.when.holds(facts)? {
                return Some(rule.next);
            }
        }
        Some(self.otherwise)
    }

    pub fn edges(&self) -> Vec<Option<NodeId>> {
        let mut edges: Vec<_> = self.rules.iter().map(|r| r.next).collect();
        edges.push(self.otherwise);
        edges.extend(self.visit_limit.as_ref().map(|l| l.next));
        edges
    }

    pub fn edges_mut(&mut self) -> Vec<&mut Option<NodeId>> {
        let mut edges: Vec<_> = self.rules.iter_mut().map(|r| &mut r.next).collect();
        edges.push(&mut self.otherwise);
        edges.extend(self.visit_limit.as_mut().map(|l| &mut l.next));
        edges
    }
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
            Node::Condition(_) => "condition",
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
            Node::Condition(c) => c.edges_mut(),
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
            Node::Condition(c) => c.edges(),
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
    /// A condition whose visit limit allows no visit.
    InvalidVisitLimit(NodeId),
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
        // A back edge from a message or condition would run a prefix action
        // again.
        for node in self.nodes.values() {
            if !matches!(node, Node::LikeComment { .. } | Node::PublicReply { .. }) {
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
                Node::Condition(c) => {
                    if c.visit_limit.as_ref().is_some_and(|l| l.max_visits == 0) {
                        errors.push(FlowError::InvalidVisitLimit(*id));
                    }
                }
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
    fn a_condition_round_trips_and_its_visit_limit_defaults_to_three() {
        let json = json!({
            "start": id(1),
            "nodes": {
                id(1).to_string(): {
                    "type": "condition",
                    "rules": [{"when": {"fact": "follow_status", "operator": "is", "value": "yes"},
                               "next": id(2)}],
                    "else": null,
                    "visit_limit": {"max_visits": 3, "next": id(2)}
                },
                id(2).to_string(): {"type": "send_message", "text": "Here", "next": null}
            }
        });
        let mut flow: Flow = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(serde_json::to_value(&flow).unwrap(), json);
        assert_eq!(flow.validate(FlowOrigin::Comment), Ok(()));
        let Node::Condition(condition) = flow.nodes.get_mut(&id(1)).unwrap() else {
            unreachable!()
        };
        assert_eq!(condition.edges(), [Some(id(2)), None, Some(id(2))]);
        let limit: VisitLimit = serde_json::from_value(json!({"next": null})).unwrap();
        assert_eq!(limit.max_visits, DEFAULT_MAX_VISITS);
        condition.visit_limit.as_mut().unwrap().max_visits = 0;
        condition.otherwise = Some(id(7));
        assert_eq!(
            flow.validate(FlowOrigin::Comment),
            Err(vec![
                FlowError::DanglingEdge {
                    from: id(1),
                    to: id(7)
                },
                FlowError::InvalidVisitLimit(id(1)),
            ])
        );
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
