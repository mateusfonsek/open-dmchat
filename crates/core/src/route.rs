//! The inbound routing policy (ADR-0012):
//! `route(event, contact_state, live_triggers) -> decision`.
//!
//! Rules, first match wins:
//!
//! 1. Tap → continue from the button's target.
//! 2. Pending question → the message is the answer. *(added with questions)*
//! 3. **Trigger** → start a new run. When several triggers match, only the
//!    most specific fires (specific post over any post); ties go to the most
//!    recently created automation. The new run supersedes the contact's
//!    active run (ADR-0003).
//! 4. Default reply. *(later)*
//! 5. Otherwise the event is only recorded.
//!
//! Always:
//!
//! - an echo of one of our own sends triggers nothing;
//! - any other echo is a **human reply**: it cancels the contact's active run
//!   and pauses the contact for the Account's configured duration;
//! - a **paused** contact triggers nothing at all;
//! - the runs-per-hour loop guard stops a contact from starting more runs.
//!
//! The account's own comments never reach `route`: they are dropped when the
//! webhook is parsed, before a contact exists for them.

use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use crate::trigger::{Comment, LiveTrigger, PostScope};

/// An inbound event of a contact, channel-neutral.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Comment(Comment),
    Tap {
        run_id: Uuid,
    },
    /// A message the Instagram account sent to the contact, echoed back by
    /// the channel. `ours` is true when it is one of DMChat's sends (its
    /// platform message id is in the outbox).
    Echo {
        ours: bool,
    },
}

/// The Account's routing settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Policy {
    /// How long a human reply pauses the contact.
    pub human_reply_pause: Duration,
    /// Loop guard: steps one run may execute before it is stopped.
    pub max_steps_per_run: u32,
    /// Loop guard: runs one contact may start per rolling hour.
    pub max_runs_per_contact_per_hour: u32,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            human_reply_pause: Duration::hours(24),
            max_steps_per_run: 50,
            max_runs_per_contact_per_hour: 10,
        }
    }
}

impl Policy {
    /// Whether a run that already executed `done` steps may execute `more`.
    pub fn allows_steps(&self, done: u32, more: usize) -> bool {
        u64::from(done) + more as u64 <= u64::from(self.max_steps_per_run)
    }
}

/// What routing needs to know about the contact, as of `now`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactState {
    /// When the event is routed.
    pub now: DateTime<Utc>,
    /// Automations are off for the contact until then (a human reply).
    pub paused_until: Option<DateTime<Utc>>,
    /// The contact's active run, if any (at most one, ADR-0003).
    pub active_run: Option<Uuid>,
    /// Runs started for the contact in the hour before `now`.
    pub runs_in_last_hour: u32,
    pub policy: Policy,
}

impl ContactState {
    /// A contact with no history, routed at `now` under the default policy.
    pub fn new(now: DateTime<Utc>) -> Self {
        Self {
            now,
            paused_until: None,
            active_run: None,
            runs_in_last_hour: 0,
            policy: Policy::default(),
        }
    }

    pub fn is_paused(&self) -> bool {
        self.paused_until.is_some_and(|until| until > self.now)
    }
}

/// What to do with an inbound event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    ContinueTap {
        resume: bool,
    },
    /// Start a new run of the automation that owns the trigger, cancelling
    /// the contact's active run (`supersedes`) with the reason `superseded`.
    StartRun {
        automation_id: Uuid,
        trigger_id: Uuid,
        supersedes: Option<Uuid>,
    },
    /// A human reply: cancel the active run (reason `human_reply`) and pause
    /// the contact until `until`.
    PauseContact {
        until: DateTime<Utc>,
        cancel_run: Option<Uuid>,
    },
    /// A trigger matched but a safety rule held it back: the event is only
    /// recorded, with the reason.
    Hold(HoldReason),
    /// Nothing to run: the event is only recorded.
    Record,
}

/// Why a matching event started nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoldReason {
    /// The contact is paused (a human is replying).
    Paused,
    /// The contact reached the runs-per-hour loop guard.
    MaxRunsPerHour,
}

impl HoldReason {
    /// Stable value stored with the recorded event.
    pub fn as_str(self) -> &'static str {
        match self {
            HoldReason::Paused => "paused",
            HoldReason::MaxRunsPerHour => "max_runs_per_hour",
        }
    }
}

/// Decides what an inbound event does.
///
/// `live_triggers` are the triggers of active automations, **newest
/// automation first**: among equally specific matches the first one wins.
pub fn route(event: &Event, contact: &ContactState, live_triggers: &[LiveTrigger]) -> Decision {
    match event {
        Event::Echo { ours: true } => Decision::Record,
        Event::Echo { ours: false } => Decision::PauseContact {
            until: contact.now + contact.policy.human_reply_pause,
            cancel_run: contact.active_run,
        },
        Event::Tap { run_id } => {
            let resume = contact.active_run == Some(*run_id);
            if contact.is_paused() {
                Decision::Hold(HoldReason::Paused)
            } else if !resume
                && contact.runs_in_last_hour >= contact.policy.max_runs_per_contact_per_hour
            {
                Decision::Hold(HoldReason::MaxRunsPerHour)
            } else {
                Decision::ContinueTap { resume }
            }
        }
        Event::Comment(comment) => {
            let Some(live) = most_specific(comment, live_triggers) else {
                return Decision::Record;
            };
            if contact.is_paused() {
                Decision::Hold(HoldReason::Paused)
            } else if contact.runs_in_last_hour >= contact.policy.max_runs_per_contact_per_hour {
                Decision::Hold(HoldReason::MaxRunsPerHour)
            } else {
                Decision::StartRun {
                    automation_id: live.automation_id,
                    trigger_id: live.trigger_id,
                    supersedes: contact.active_run,
                }
            }
        }
    }
}

/// The matching trigger that fires: specific post over any post, then the
/// first in `live_triggers` (the newest automation).
fn most_specific<'a>(
    comment: &Comment,
    live_triggers: &'a [LiveTrigger],
) -> Option<&'a LiveTrigger> {
    let specificity = |live: &LiveTrigger| match live.trigger.post_scope {
        PostScope::Specific { .. } => 1,
        PostScope::Any => 0,
    };
    live_triggers
        .iter()
        .filter(|live| live.trigger.matches(comment))
        .fold(None, |best: Option<&LiveTrigger>, live| match best {
            Some(best) if specificity(best) >= specificity(live) => Some(best),
            _ => Some(live),
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trigger::CommentTrigger;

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

    fn specific(media: &str) -> PostScope {
        PostScope::Specific {
            media_id: media.into(),
        }
    }

    fn comment(media: &str, text: &str, is_reply: bool) -> Event {
        Event::Comment(Comment {
            media_id: media.into(),
            text: text.into(),
            is_reply,
        })
    }

    fn now() -> DateTime<Utc> {
        DateTime::from_timestamp(1_900_000_000, 0).unwrap()
    }

    fn contact() -> ContactState {
        ContactState::new(now())
    }

    fn starts(n: u128, supersedes: Option<Uuid>) -> Decision {
        Decision::StartRun {
            automation_id: Uuid::from_u128(100 + n),
            trigger_id: Uuid::from_u128(n),
            supersedes,
        }
    }

    #[test]
    fn a_matching_root_comment_starts_a_run() {
        let triggers = [
            live(1, PostScope::Any, "price"),
            live(2, specific("m1"), "link"),
        ];
        assert_eq!(
            route(&comment("m1", "LINK!", false), &contact(), &triggers),
            starts(2, None)
        );
    }

    #[test]
    fn non_matching_events_are_only_recorded() {
        let triggers = [live(2, specific("m1"), "link")];
        for event in [
            comment("m1", "linkedin", false),
            comment("m2", "link", false),
            comment("m1", "link", true),
        ] {
            assert_eq!(
                route(&event, &contact(), &triggers),
                Decision::Record,
                "{event:?}"
            );
        }
        assert_eq!(
            route(&comment("m1", "link", false), &contact(), &[]),
            Decision::Record
        );
    }

    #[test]
    fn a_specific_post_trigger_wins_over_an_any_post_trigger() {
        // The any-post automation is newer (listed first) but less specific.
        let triggers = [
            live(1, PostScope::Any, "link"),
            live(2, specific("m1"), "link"),
        ];
        assert_eq!(
            route(&comment("m1", "link", false), &contact(), &triggers),
            starts(2, None)
        );
        // On another post only the any-post trigger matches.
        assert_eq!(
            route(&comment("m2", "link", false), &contact(), &triggers),
            starts(1, None)
        );
    }

    #[test]
    fn the_newest_automation_wins_among_equally_specific_triggers() {
        let triggers = [
            live(1, specific("m1"), "link"),
            live(2, specific("m1"), "link"),
            live(3, PostScope::Any, "link"),
            live(4, PostScope::Any, "link"),
        ];
        assert_eq!(
            route(&comment("m1", "link", false), &contact(), &triggers),
            starts(1, None)
        );
        assert_eq!(
            route(&comment("m2", "link", false), &contact(), &triggers),
            starts(3, None)
        );
    }

    #[test]
    fn a_new_run_supersedes_the_active_run() {
        let active = Uuid::from_u128(7);
        let state = ContactState {
            active_run: Some(active),
            ..contact()
        };
        assert_eq!(
            route(
                &comment("m1", "link", false),
                &state,
                &[live(1, PostScope::Any, "link")]
            ),
            starts(1, Some(active))
        );
    }

    #[test]
    fn a_paused_contact_triggers_nothing_until_the_pause_ends() {
        let triggers = [live(1, PostScope::Any, "link")];
        let paused = ContactState {
            paused_until: Some(now() + Duration::minutes(1)),
            active_run: Some(Uuid::from_u128(7)),
            ..contact()
        };
        assert_eq!(
            route(&comment("m1", "link", false), &paused, &triggers),
            Decision::Hold(HoldReason::Paused)
        );
        // A non-matching comment is simply recorded, paused or not.
        assert_eq!(
            route(&comment("m1", "hello", false), &paused, &triggers),
            Decision::Record
        );
        let expired = ContactState {
            paused_until: Some(now()),
            ..contact()
        };
        assert_eq!(
            route(&comment("m1", "link", false), &expired, &triggers),
            starts(1, None)
        );
    }

    #[test]
    fn an_echo_of_our_own_send_triggers_nothing() {
        let state = ContactState {
            active_run: Some(Uuid::from_u128(7)),
            ..contact()
        };
        assert_eq!(
            route(
                &Event::Echo { ours: true },
                &state,
                &[live(1, PostScope::Any, "link")]
            ),
            Decision::Record
        );
    }

    #[test]
    fn a_human_reply_cancels_the_active_run_and_pauses_for_the_configured_time() {
        let state = ContactState {
            active_run: Some(Uuid::from_u128(7)),
            policy: Policy {
                human_reply_pause: Duration::hours(2),
                ..Policy::default()
            },
            ..contact()
        };
        assert_eq!(
            route(&Event::Echo { ours: false }, &state, &[]),
            Decision::PauseContact {
                until: now() + Duration::hours(2),
                cancel_run: Some(Uuid::from_u128(7)),
            }
        );
        // A human reply while already paused renews the pause.
        let paused = ContactState {
            paused_until: Some(now() + Duration::minutes(5)),
            active_run: None,
            ..contact()
        };
        assert_eq!(
            route(&Event::Echo { ours: false }, &paused, &[]),
            Decision::PauseContact {
                until: now() + Duration::hours(24),
                cancel_run: None,
            }
        );
    }

    #[test]
    fn the_runs_per_hour_guard_holds_new_runs_back() {
        let triggers = [live(1, PostScope::Any, "link")];
        let policy = Policy {
            max_runs_per_contact_per_hour: 3,
            ..Policy::default()
        };
        let at = |runs| ContactState {
            runs_in_last_hour: runs,
            policy,
            ..contact()
        };
        assert_eq!(
            route(&comment("m1", "link", false), &at(2), &triggers),
            starts(1, None)
        );
        assert_eq!(
            route(&comment("m1", "link", false), &at(3), &triggers),
            Decision::Hold(HoldReason::MaxRunsPerHour)
        );
    }

    #[test]
    fn the_steps_guard_allows_up_to_the_maximum() {
        let policy = Policy {
            max_steps_per_run: 3,
            ..Policy::default()
        };
        assert!(policy.allows_steps(0, 3));
        assert!(policy.allows_steps(2, 1));
        assert!(!policy.allows_steps(2, 2));
        assert!(!policy.allows_steps(0, 4));
    }
}
