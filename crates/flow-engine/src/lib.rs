//! Pure flow engine: the flow schema and its validator ([`flow`]), the
//! interpreter [`step`] and Quick Automation templates with [`render`]
//! (ADR-0005).
//!
//! The engine only runs plain flows: toggles and answers are resolved by
//! `render` before a flow ever reaches `step`. This crate performs no I/O.

pub mod catalog;
pub mod engine;
pub mod flow;
pub mod template;

pub use engine::{ContactSnapshot, Effect, Input, RunState, RunStatus, Step, StepError, step};
pub use flow::{Fact, Facts, Flow, FlowError, FlowOrigin, FollowStatus, Node, NodeId};
pub use template::{Template, render};
