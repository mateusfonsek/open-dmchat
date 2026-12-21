//! Channel messaging policy: how each message of a run reaches the contact.
//!
//! ADR-0013: the first message of a run started by a comment is sent as a
//! private reply to that comment (one per comment); every later message is a
//! regular message, which needs an open messaging window. Window tracking is
//! added with the tickets that send more than one message.

/// How a message is addressed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Delivery {
    /// A private reply to the comment that started the run.
    PrivateReply { comment_id: String },
    /// A regular message in the contact's direct-message thread.
    Direct,
}

/// The delivery of a run's next message, given the comment that started it
/// (if any) and whether that comment's private reply was already used.
pub fn next_delivery(origin_comment_id: Option<&str>, private_reply_used: bool) -> Delivery {
    match origin_comment_id {
        Some(comment_id) if !private_reply_used => Delivery::PrivateReply {
            comment_id: comment_id.to_owned(),
        },
        _ => Delivery::Direct,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_first_message_of_a_comment_run_is_a_private_reply() {
        assert_eq!(
            next_delivery(Some("c1"), false),
            Delivery::PrivateReply {
                comment_id: "c1".into()
            }
        );
        assert_eq!(next_delivery(Some("c1"), true), Delivery::Direct);
        assert_eq!(next_delivery(None, false), Delivery::Direct);
    }
}
