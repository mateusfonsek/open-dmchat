//! Channel-neutral message model (text, postback and URL buttons) and
//! per-channel capability validation.
//!
//! A [`Message`] is what a flow step wants to say. Each channel decides how to
//! deliver it (for Instagram, text with buttons becomes a button template) and
//! which messages it can deliver at all ([`validate_instagram`]).
//!
//! This crate performs no I/O.

use serde::{Deserialize, Serialize};

/// A message to send to a contact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub text: String,
    /// Buttons shown inside the message bubble. Empty for a plain text message.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub buttons: Vec<Button>,
}

impl Message {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            buttons: Vec::new(),
        }
    }
}

/// A tappable choice inside a message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Button {
    pub title: String,
    #[serde(flatten)]
    pub action: ButtonAction,
}

impl Button {
    pub fn url(title: impl Into<String>, url: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            action: ButtonAction::Url { url: url.into() },
        }
    }
}

/// What a button does when tapped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ButtonAction {
    /// Opens a web page. A click on it is not a tap: the flow is not told.
    Url { url: String },
    /// Sends `payload` back to DMChat as a tap (ADR-0002). The payload is an
    /// opaque, signed token produced by the sender, never by the flow author.
    Postback { payload: String },
}

/// The part of a message a [`ContentError`] is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Field {
    Text,
    /// The list of buttons as a whole (e.g. too many).
    Buttons,
    ButtonTitle(usize),
    ButtonUrl(usize),
}

/// How a message breaks a channel's limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Violation {
    Empty,
    /// Longer than `max` units (bytes or characters, see [`Unit`]).
    TooLong {
        max: usize,
        unit: Unit,
    },
    TooMany {
        max: usize,
    },
    /// Not an absolute `https` URL with a host.
    InvalidUrl,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Unit {
    /// UTF-8 bytes.
    Bytes,
    /// Unicode scalar values.
    Chars,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ContentError {
    pub field: Field,
    pub violation: Violation,
}

/// Instagram limits (verified shapes, see ADR-0007 and the Send API).
pub mod instagram {
    /// Each public reply is a comment.
    pub const PUBLIC_REPLY_MAX_CHARS: usize = 2200;
    /// A plain text message: at most 1000 UTF-8 bytes.
    pub const TEXT_MAX_BYTES: usize = 1000;
    /// Text of a message with buttons (a button template): at most 640 characters.
    pub const BUTTON_TEXT_MAX_CHARS: usize = 640;
    /// A button template holds 1 to 3 buttons.
    pub const MAX_BUTTONS: usize = 3;
    /// Button titles: at most 20 characters.
    pub const BUTTON_TITLE_MAX_CHARS: usize = 20;
}

/// Validate one public reply independently of direct message limits.
pub fn validate_instagram_public_reply(text: &str) -> Result<(), Violation> {
    if text.trim().is_empty() {
        Err(Violation::Empty)
    } else if text.chars().count() > instagram::PUBLIC_REPLY_MAX_CHARS {
        Err(Violation::TooLong {
            max: instagram::PUBLIC_REPLY_MAX_CHARS,
            unit: Unit::Chars,
        })
    } else {
        Ok(())
    }
}

/// Checks that Instagram can deliver `message`. Returns every problem found,
/// so a form can show them all at once.
pub fn validate_instagram(message: &Message) -> Result<(), Vec<ContentError>> {
    use instagram::*;
    let mut errors = Vec::new();
    let mut push = |field, violation| errors.push(ContentError { field, violation });

    if message.text.trim().is_empty() {
        push(Field::Text, Violation::Empty);
    } else if message.buttons.is_empty() {
        if message.text.len() > TEXT_MAX_BYTES {
            push(
                Field::Text,
                Violation::TooLong {
                    max: TEXT_MAX_BYTES,
                    unit: Unit::Bytes,
                },
            );
        }
    } else if message.text.chars().count() > BUTTON_TEXT_MAX_CHARS {
        push(
            Field::Text,
            Violation::TooLong {
                max: BUTTON_TEXT_MAX_CHARS,
                unit: Unit::Chars,
            },
        );
    }

    if message.buttons.len() > MAX_BUTTONS {
        push(Field::Buttons, Violation::TooMany { max: MAX_BUTTONS });
    }
    for (index, button) in message.buttons.iter().enumerate() {
        if button.title.trim().is_empty() {
            push(Field::ButtonTitle(index), Violation::Empty);
        } else if button.title.chars().count() > BUTTON_TITLE_MAX_CHARS {
            push(
                Field::ButtonTitle(index),
                Violation::TooLong {
                    max: BUTTON_TITLE_MAX_CHARS,
                    unit: Unit::Chars,
                },
            );
        }
        match &button.action {
            ButtonAction::Url { url } if url.trim().is_empty() => {
                push(Field::ButtonUrl(index), Violation::Empty)
            }
            ButtonAction::Url { url } if !is_https_url(url) => {
                push(Field::ButtonUrl(index), Violation::InvalidUrl)
            }
            ButtonAction::Url { .. } | ButtonAction::Postback { .. } => {}
        }
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

/// An absolute `https` URL with a host, without surrounding whitespace.
pub fn is_https_url(value: &str) -> bool {
    // The URL parser repairs missing slashes, backslashes and whitespace.
    // We send the original string, so require an explicit authority.
    if !value
        .get(..8)
        .is_some_and(|s| s.eq_ignore_ascii_case("https://"))
        || value[8..].starts_with('/')
        || value
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '\\')
    {
        return false;
    }
    match url::Url::parse(value) {
        Ok(url) => url.scheme() == "https" && url.host_str().is_some_and(|h| !h.is_empty()),
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn errors(message: &Message) -> Vec<ContentError> {
        validate_instagram(message).err().unwrap_or_default()
    }

    fn err(field: Field, violation: Violation) -> ContentError {
        ContentError { field, violation }
    }

    #[test]
    fn plain_text_is_limited_to_1000_bytes() {
        assert!(validate_instagram(&Message::text("a".repeat(1000))).is_ok());
        assert!(validate_instagram(&Message::text("📩".repeat(250))).is_ok());
        assert_eq!(
            errors(&Message::text(format!("{}a", "📩".repeat(250)))),
            [err(
                Field::Text,
                Violation::TooLong {
                    max: 1000,
                    unit: Unit::Bytes
                }
            )]
        );
        // 'é' is two bytes: 501 of them are 1002 bytes but 501 characters.
        assert_eq!(
            errors(&Message::text("é".repeat(501))),
            [err(
                Field::Text,
                Violation::TooLong {
                    max: 1000,
                    unit: Unit::Bytes
                }
            )]
        );
    }

    #[test]
    fn text_with_buttons_is_limited_to_640_characters() {
        let button = Button::url("Open", "https://example.com");
        let ok = Message {
            text: "é".repeat(640),
            buttons: vec![button.clone()],
        };
        assert!(validate_instagram(&ok).is_ok());
        let long = Message {
            text: "a".repeat(641),
            buttons: vec![button],
        };
        assert_eq!(
            errors(&long),
            [err(
                Field::Text,
                Violation::TooLong {
                    max: 640,
                    unit: Unit::Chars
                }
            )]
        );
    }

    #[test]
    fn empty_text_is_rejected() {
        assert_eq!(
            errors(&Message::text("  ")),
            [err(Field::Text, Violation::Empty)]
        );
    }

    #[test]
    fn at_most_three_buttons_with_short_titles_and_https_urls() {
        let message = Message {
            text: "Here you go".into(),
            buttons: vec![
                Button::url("", "https://example.com"),
                Button::url("x".repeat(21), "http://example.com"),
                Button::url("ok", "not a url"),
                Button::url("ok", ""),
            ],
        };
        assert_eq!(
            errors(&message),
            [
                err(Field::Buttons, Violation::TooMany { max: 3 }),
                err(Field::ButtonTitle(0), Violation::Empty),
                err(
                    Field::ButtonTitle(1),
                    Violation::TooLong {
                        max: 20,
                        unit: Unit::Chars
                    }
                ),
                err(Field::ButtonUrl(1), Violation::InvalidUrl),
                err(Field::ButtonUrl(2), Violation::InvalidUrl),
                err(Field::ButtonUrl(3), Violation::Empty),
            ]
        );
    }

    #[test]
    fn https_urls() {
        assert!(is_https_url("https://example.com/path?q=1"));
        for bad in [
            "http://example.com",
            "https://",
            "example.com",
            " https://example.com",
            "javascript:alert(1)",
        ] {
            assert!(!is_https_url(bad), "{bad}");
        }
    }

    #[test]
    fn serialises_buttons_with_a_type_tag() {
        let message = Message {
            text: "hi".into(),
            buttons: vec![Button::url("Open", "https://example.com")],
        };
        let json = serde_json::to_value(&message).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"text":"hi","buttons":[{"title":"Open","type":"url","url":"https://example.com"}]})
        );
        assert_eq!(serde_json::from_value::<Message>(json).unwrap(), message);
    }
}
