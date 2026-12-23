//! One id per message, whichever side of Meta's API names it.
//!
//! The Send API and the webhooks give the same message different ids. Both are
//! base64 with `Z` written as `ZA` and `=` as `ZD`, and decode to
//! `new_ig_dm_item:1:IGMessageID:<account>:<thread>:<message>` in the Send
//! API's answer and `ig_dm_item:1:IGMessageID:…` in webhooks (measured, see
//! `docs/research/meta-api-behaviour.md`). Compared as they are, the echo of
//! our own send looks like a human reply. Events keep the id they came with,
//! which is what redeliveries are deduplicated on.

use base64::{
    Engine,
    alphabet::STANDARD,
    engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig},
};

const BASE64: GeneralPurpose = GeneralPurpose::new(
    &STANDARD,
    GeneralPurposeConfig::new()
        .with_decode_padding_mode(DecodePaddingMode::Indifferent)
        .with_decode_allow_trailing_bits(true),
);

/// Starts the part both forms share.
const SHARED: &str = "IGMessageID:";

/// The part of `id` that is the same in the Send API and in webhooks, or `id`
/// itself when it has another form (Meta documents ids as opaque).
pub fn canonical(id: &str) -> String {
    shared_part(id).unwrap_or_else(|| id.to_owned())
}

fn shared_part(id: &str) -> Option<String> {
    let mut encoded = String::with_capacity(id.len());
    let mut chars = id.chars();
    while let Some(c) = chars.next() {
        encoded.push(match c {
            'Z' => match chars.next()? {
                'A' => 'Z',
                'D' => '=',
                _ => return None,
            },
            other => other,
        });
    }
    let decoded = String::from_utf8(BASE64.decode(encoded).ok()?).ok()?;
    let start = decoded.find(SHARED)?;
    Some(decoded[start..].to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode(plain: &str) -> String {
        base64::engine::general_purpose::STANDARD
            .encode(plain)
            .replace('Z', "ZA")
            .replace('=', "ZD")
    }

    #[test]
    fn both_forms_of_one_message_are_equal() {
        // Lengths that need zero, one and two padding characters.
        for message in ["1000", "10001", "100012"] {
            let shared = format!("IGMessageID:17840000000000001:3402:{message}");
            let sent = encode(&format!("new_ig_dm_item:1:{shared}"));
            let echoed = encode(&format!("ig_dm_item:1:{shared}"));
            assert_ne!(sent, echoed);
            assert_eq!(canonical(&sent), shared);
            assert_eq!(canonical(&echoed), shared);
        }
    }

    #[test]
    fn different_messages_stay_different() {
        let id = |m| encode(&format!("ig_dm_item:1:IGMessageID:1:2:{m}"));
        assert_ne!(canonical(&id("3")), canonical(&id("4")));
    }

    #[test]
    fn ids_of_another_form_are_kept() {
        for id in ["mid.1", "", "Z", "ZB", "é", "bWlk", &encode("other:1")] {
            assert_eq!(canonical(id), id);
        }
    }
}
