//! The interpreter:
//! `step(flow_version, run_state, contact_snapshot, input) -> {state, effects}`.
//!
//! `step` moves a run from where it stands through as many steps as it can
//! without waiting, and returns the new state plus the effects to commit with
//! it (ADR-0009: state and outbox in one transaction). It never performs them.
//!
//! A run only ever waits on questions and delays (ADR-0002). Extension points:
//!
//! - [`Input`] grows
//!   `Answer`, `Timeout` and the result of a live lookup such as the follow
//!   status (a condition step returns an effect asking for it and is resumed
//!   with the answer);
//! - [`ContactSnapshot`] grows the contact fields conditions and texts read.

use serde::{Deserialize, Serialize};

use crate::flow::{ButtonAction, Flow, Node, NodeId, SendMessage};

/// Safety net within one call: a flow that keeps moving without sending or
/// waiting is a bug. Loop guards across calls (steps per run, runs per
/// contact) live with the routing rules.
pub const MAX_STEPS_PER_CALL: usize = 100;

/// Where a run stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Running,
    WaitingQuestion,
    WaitingDelay,
    Completed,
    Cancelled,
    Failed,
}

impl RunStatus {
    /// Stable value of the `run.status` column.
    pub fn as_str(self) -> &'static str {
        match self {
            RunStatus::Running => "running",
            RunStatus::WaitingQuestion => "waiting_question",
            RunStatus::WaitingDelay => "waiting_delay",
            RunStatus::Completed => "completed",
            RunStatus::Cancelled => "cancelled",
            RunStatus::Failed => "failed",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "running" => RunStatus::Running,
            "waiting_question" => RunStatus::WaitingQuestion,
            "waiting_delay" => RunStatus::WaitingDelay,
            "completed" => RunStatus::Completed,
            "cancelled" => RunStatus::Cancelled,
            "failed" => RunStatus::Failed,
            _ => return None,
        })
    }

    /// A run in this status still counts as the contact's active run.
    pub fn is_active(self) -> bool {
        matches!(
            self,
            RunStatus::Running | RunStatus::WaitingQuestion | RunStatus::WaitingDelay
        )
    }
}

/// The engine's view of a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunState {
    pub status: RunStatus,
    /// The step the run is at (waiting on), or `None` before it starts and
    /// after it ends.
    pub current_node: Option<NodeId>,
}

impl RunState {
    /// A run that has not executed any step yet.
    pub fn new() -> Self {
        Self {
            status: RunStatus::Running,
            current_node: None,
        }
    }
}

impl Default for RunState {
    fn default() -> Self {
        Self::new()
    }
}

/// What the engine may read about the contact.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ContactSnapshot {
    pub username: Option<String>,
}

/// Why `step` is called.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    /// A new run begins at the flow's start.
    Start,
    /// Continue from a button in this version, independent of the current step.
    Tap { node: NodeId, button: uuid::Uuid },
}

/// Work for the caller, committed together with the new state.
/// LikeComment and PublicReply only apply at the start of a comment-started
/// run, before its first message. A resumed run cannot emit them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    LikeComment {
        node: NodeId,
    },
    PublicReply {
        node: NodeId,
        variants: Vec<String>,
    },
    /// Send `message` to the contact. How it is addressed (private reply or
    /// regular message) is the channel messaging policy's decision.
    SendMessage {
        node: NodeId,
        message: SendMessage,
    },
}

/// The outcome of one call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub state: RunState,
    pub effects: Vec<Effect>,
    /// Steps executed by this call, in order (for Activity).
    pub executed: Vec<(NodeId, &'static str)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepError {
    /// The input does not apply to a run in this state.
    NotApplicable { status: RunStatus },
    /// The flow points to a node it does not have.
    UnknownNode(NodeId),
    /// More than [`MAX_STEPS_PER_CALL`] steps without stopping.
    TooManySteps,
}

impl std::fmt::Display for StepError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StepError::NotApplicable { status } => {
                write!(f, "input does not apply to a {} run", status.as_str())
            }
            StepError::UnknownNode(id) => write!(f, "flow has no node {id}"),
            StepError::TooManySteps => {
                write!(f, "more than {MAX_STEPS_PER_CALL} steps without stopping")
            }
        }
    }
}

impl std::error::Error for StepError {}

/// Advances a run. See the module documentation.
pub fn step(
    flow: &Flow,
    state: &RunState,
    _contact: &ContactSnapshot,
    input: Input,
) -> Result<Step, StepError> {
    let mut next = match input {
        Input::Tap { node, button } if state.status.is_active() => {
            let Some(Node::SendMessage(message)) = flow.nodes.get(&node) else {
                return Err(StepError::UnknownNode(node));
            };
            let Some(ButtonAction::Postback { next }) = message
                .buttons
                .iter()
                .find(|b| b.id == button)
                .map(|b| &b.action)
            else {
                return Err(StepError::NotApplicable {
                    status: state.status,
                });
            };
            *next
        }
        Input::Tap { .. } => {
            return Err(StepError::NotApplicable {
                status: state.status,
            });
        }
        Input::Start => {
            if state.status != RunStatus::Running || state.current_node.is_some() {
                return Err(StepError::NotApplicable {
                    status: state.status,
                });
            }
            flow.start
        }
    };
    let mut effects = Vec::new();
    let mut executed = Vec::new();
    while let Some(id) = next {
        if executed.len() >= MAX_STEPS_PER_CALL {
            return Err(StepError::TooManySteps);
        }
        let node = flow.nodes.get(&id).ok_or(StepError::UnknownNode(id))?;
        executed.push((id, node.kind()));
        next = match node {
            Node::LikeComment { next } => {
                effects.push(Effect::LikeComment { node: id });
                *next
            }
            Node::PublicReply { variants, next } => {
                effects.push(Effect::PublicReply {
                    node: id,
                    variants: variants.clone(),
                });
                *next
            }
            Node::SendMessage(m) => {
                effects.push(Effect::SendMessage {
                    node: id,
                    message: m.clone(),
                });
                m.next
            }
        };
    }
    Ok(Step {
        state: RunState {
            status: RunStatus::Completed,
            current_node: None,
        },
        effects,
        executed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flow::Button;
    use uuid::Uuid;

    fn id(n: u128) -> Uuid {
        Uuid::from_u128(n)
    }

    fn message(text: &str, next: Option<u128>) -> Node {
        Node::SendMessage(SendMessage {
            text: text.into(),
            buttons: vec![Button {
                id: Uuid::from_u128(1000 + next.unwrap_or(0)),
                title: "Open".into(),
                action: ButtonAction::Url {
                    url: "https://example.com".into(),
                },
            }],
            next: next.map(id),
        })
    }

    fn flow(start: Option<u128>, nodes: Vec<(u128, Node)>) -> Flow {
        Flow {
            start: start.map(id),
            nodes: nodes.into_iter().map(|(n, node)| (id(n), node)).collect(),
        }
    }

    #[test]
    fn start_sends_every_message_in_order_and_completes() {
        let f = flow(
            Some(1),
            vec![(1, message("first", Some(2))), (2, message("second", None))],
        );
        let out = step(
            &f,
            &RunState::new(),
            &ContactSnapshot::default(),
            Input::Start,
        )
        .unwrap();
        assert_eq!(out.state.status, RunStatus::Completed);
        assert_eq!(
            out.executed,
            [(id(1), "send_message"), (id(2), "send_message")]
        );
        assert_eq!(out.effects.len(), 2);
        for (effect, expected) in out.effects.iter().zip(["first", "second"]) {
            let Effect::SendMessage { message, .. } = effect else {
                panic!("expected message")
            };
            assert_eq!(message.text, expected);
            assert_eq!(
                message.buttons[0].action,
                ButtonAction::Url {
                    url: "https://example.com".into()
                }
            );
        }
    }

    #[test]
    fn an_empty_flow_completes_without_effects() {
        let out = step(
            &flow(None, vec![]),
            &RunState::new(),
            &ContactSnapshot::default(),
            Input::Start,
        )
        .unwrap();
        assert_eq!(out.state.status, RunStatus::Completed);
        assert!(out.effects.is_empty());
    }

    #[test]
    fn start_only_applies_to_a_new_run() {
        let done = RunState {
            status: RunStatus::Completed,
            current_node: None,
        };
        assert_eq!(
            step(
                &flow(None, vec![]),
                &done,
                &ContactSnapshot::default(),
                Input::Start
            ),
            Err(StepError::NotApplicable {
                status: RunStatus::Completed
            })
        );
    }

    #[test]
    fn broken_and_looping_flows_fail_instead_of_spinning() {
        let dangling = flow(Some(1), vec![(1, message("a", Some(9)))]);
        assert_eq!(
            step(
                &dangling,
                &RunState::new(),
                &ContactSnapshot::default(),
                Input::Start
            ),
            Err(StepError::UnknownNode(id(9)))
        );
        let looping = flow(Some(1), vec![(1, message("a", Some(1)))]);
        assert_eq!(
            step(
                &looping,
                &RunState::new(),
                &ContactSnapshot::default(),
                Input::Start
            ),
            Err(StepError::TooManySteps)
        );
    }
}
