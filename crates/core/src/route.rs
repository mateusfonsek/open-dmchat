//! The inbound routing policy (ADR-0012):
//! `route(event, contact_state, live_triggers) -> decision`.
//!
//! Rules, first match wins:
//!
//! 1. Tap → continue from the button's target. *(added with taps)*
//! 2. Pending question → the message is the answer. *(added with questions)*
//! 3. **Trigger** → start a new run.
//! 4. Default reply. *(later)*
//! 5. Otherwise the event is only recorded.
//!
//! Always-rules that later tickets add here: a paused contact triggers
//! nothing, echoes never trigger, and when several triggers match only the
//! most specific fires. The account's own comments never reach `route`: they
//! are dropped when the webhook is parsed, before a contact exists for them.

use uuid::Uuid;

use crate::trigger::{Comment, LiveTrigger};

/// An inbound event of a contact, channel-neutral.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Comment(Comment),
}

/// What routing needs to know about the contact. Grows with the rules that
/// need it (paused until, active run, pending question).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ContactState {}

/// What to do with an inbound event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// Start a new run of the automation that owns the trigger.
    StartRun {
        automation_id: Uuid,
        trigger_id: Uuid,
    },
    /// Nothing to run: the event is only recorded.
    Record,
}

/// Decides what an inbound event does.
///
/// `live_triggers` are the triggers of active automations, newest
/// automation first. For now the first matching trigger wins; the
/// specificity rule (specific post > any post) replaces this tie-break.
pub fn route(event: &Event, _contact: &ContactState, live_triggers: &[LiveTrigger]) -> Decision {
    match event {
        Event::Comment(comment) => live_triggers
            .iter()
            .find(|live| live.trigger.matches(comment))
            .map_or(Decision::Record, |live| Decision::StartRun {
                automation_id: live.automation_id,
                trigger_id: live.trigger_id,
            }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trigger::{CommentTrigger, PostScope};

    fn live(n: u128, scope: PostScope, keyword: &str) -> LiveTrigger {
        LiveTrigger {
            trigger_id: Uuid::from_u128(n),
            automation_id: Uuid::from_u128(100 + n),
            trigger: CommentTrigger {
                post_scope: scope,
                keywords: vec![keyword.into()],
                exclude_keywords: vec![],
                include_replies: false,
            },
        }
    }

    fn comment(media: &str, text: &str, is_reply: bool) -> Event {
        Event::Comment(Comment {
            media_id: media.into(),
            text: text.into(),
            is_reply,
        })
    }

    #[test]
    fn a_matching_root_comment_starts_a_run() {
        let triggers = [
            live(1, PostScope::Any, "price"),
            live(
                2,
                PostScope::Specific {
                    media_id: "m1".into(),
                },
                "link",
            ),
        ];
        assert_eq!(
            route(
                &comment("m1", "LINK!", false),
                &ContactState::default(),
                &triggers
            ),
            Decision::StartRun {
                automation_id: Uuid::from_u128(102),
                trigger_id: Uuid::from_u128(2)
            }
        );
    }

    #[test]
    fn non_matching_events_are_only_recorded() {
        let triggers = [live(
            2,
            PostScope::Specific {
                media_id: "m1".into(),
            },
            "link",
        )];
        let contact = ContactState::default();
        for event in [
            comment("m1", "linkedin", false),
            comment("m2", "link", false),
            comment("m1", "link", true),
        ] {
            assert_eq!(
                route(&event, &contact, &triggers),
                Decision::Record,
                "{event:?}"
            );
        }
        assert_eq!(
            route(&comment("m1", "link", false), &contact, &[]),
            Decision::Record
        );
    }
}
