//! Keyword normalisation and matching.
//!
//! A keyword matches **whole words**, ignoring case and accents: `link`
//! matches "Link!", "LÍNK" and "send the link please" but not "linkedin".
//! A keyword of several words matches them in order, next to each other
//! ("send link" matches "please SEND, link"). Punctuation never matters.
//!
//! A keyword made only of emoji or other symbols (no letter or digit) matches
//! when it appears **exactly** in the text, wherever it is ("🔥" matches
//! "love it🔥"). The emoji presentation selector (U+FE0F) is ignored, so "❤"
//! and "❤️" are the same keyword.

use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};
use unicode_properties::{GeneralCategoryGroup, UnicodeEmoji, UnicodeGeneralCategory};

/// Lowercases `text` and removes accents (combining marks after canonical
/// decomposition): "Líñk" becomes "link".
pub fn normalize(text: &str) -> String {
    text.nfd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .collect()
}

/// The words of a normalised text: maximal runs of letters and digits.
fn words(normalized: &str) -> Vec<&str> {
    normalized
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect()
}

const VARIATION_SELECTOR_16: char = '\u{FE0F}';

fn strip_presentation(text: &str) -> String {
    text.chars()
        .filter(|c| *c != VARIATION_SELECTOR_16)
        .collect()
}

/// A keyword prepared for matching.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Keyword {
    /// Normalised words, matched as a contiguous sequence of whole words.
    Words(Vec<String>),
    /// Emoji or symbols, matched exactly anywhere in the text.
    Symbols(String),
}

impl Keyword {
    /// Prepares a keyword as typed by the owner. `None` when it has nothing to
    /// match (empty or only whitespace and punctuation).
    pub fn parse(raw: &str) -> Option<Self> {
        Self::from_stored(raw).filter(|keyword| match keyword {
            Self::Words(_) => true,
            // Some emoji are punctuation. Keycaps retain U+20E3 after
            // stripping ASCII punctuation and the presentation selector.
            Self::Symbols(symbols) => symbols.chars().any(|c| {
                c.general_category_group() == GeneralCategoryGroup::Symbol
                    || c.is_emoji_char()
                    || c == '\u{20e3}'
            }),
        })
    }

    // Published triggers predate form validation. Do not silently disable
    // their keywords or exclusions when tightening the rules for new drafts.
    fn from_stored(raw: &str) -> Option<Self> {
        let normalized = normalize(raw);
        let words: Vec<String> = words(&normalized).into_iter().map(str::to_owned).collect();
        if !words.is_empty() {
            return Some(Keyword::Words(words));
        }
        let symbols: String = strip_presentation(raw)
            .chars()
            .filter(|c| !c.is_whitespace() && !c.is_ascii_punctuation())
            .collect();
        (!symbols.is_empty()).then_some(Keyword::Symbols(symbols))
    }

    pub fn matches(&self, text: &str) -> bool {
        match self {
            Keyword::Words(keyword) => {
                let normalized = normalize(text);
                let text = words(&normalized);
                text.windows(keyword.len())
                    .any(|window| window.iter().zip(keyword).all(|(a, b)| *a == b))
            }
            Keyword::Symbols(symbols) => strip_presentation(text).contains(symbols.as_str()),
        }
    }
}

/// Whether `text` contains any of `keywords` (as typed by the owner).
/// Keywords with nothing to match are skipped.
pub fn matches_any<S: AsRef<str>>(keywords: &[S], text: &str) -> bool {
    keywords
        .iter()
        .filter_map(|k| Keyword::from_stored(k.as_ref()))
        .any(|k| k.matches(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(keyword: &str, text: &str) -> bool {
        Keyword::parse(keyword).unwrap().matches(text)
    }

    #[test]
    fn normalises_case_and_accents() {
        assert_eq!(normalize("LÍÑK Ação"), "link acao");
    }

    #[test]
    fn matches_whole_words_ignoring_case_accents_and_punctuation() {
        for text in [
            "link",
            "Link!",
            "LÍNK",
            "send the link please",
            "#link",
            "link, please",
            "(LINK)",
        ] {
            assert!(hit("link", text), "{text}");
        }
        for text in ["linkedin", "links", "blink", "link2", "l i n k", ""] {
            assert!(!hit("link", text), "{text}");
        }
    }

    #[test]
    fn accented_keywords_match_plain_text_and_back() {
        assert!(hit("eu quero", "EU QUÉRO!"));
        assert!(hit("açaí", "acai"));
        assert!(hit("acai", "Açaí 🍇"));
    }

    #[test]
    fn multi_word_keywords_match_adjacent_words_in_order() {
        assert!(hit("send link", "please SEND, link"));
        assert!(!hit("send link", "link send"));
        assert!(!hit("send link", "send me the link"));
    }

    #[test]
    fn emoji_keywords_match_exactly_anywhere() {
        for emoji in ["‼️", "⁉️", "〰️", "〽️", "#️⃣", "*️⃣", "1️⃣", "🏳️‍🌈", "🇧🇷"]
        {
            assert!(hit(emoji, emoji), "{emoji}");
        }
        // Letter emoji are alphabetic, so they are words and join adjacent letters.
        assert!(hit("🅰️", "blood 🅰"));
        assert!(!hit("b", "🅰b"));
        // A published trigger still uses the rules under which it was created.
        assert!(matches_any(&["…"], "wait…"));
        assert!(hit("🔥", "love it🔥"));
        assert!(hit("❤️", "❤"));
        assert!(hit("❤", "so ❤️ this"));
        assert!(!hit("🔥", "💧"));
        // Different skin tones are different emoji.
        assert!(!hit("👍🏽", "👍🏻"));
    }

    #[test]
    fn unicode_words_symbols_and_boundaries() {
        for (key, text, expected) in [
            ("açaí", "AC\u{327}AI\u{301}!", true),
            ("send link", "SEND,\nLÍNK!", true),
            ("link", "li\u{200b}nk", false),
            ("link", "a\u{200b}link", true),
            ("привет", "ПРИВЕТ!", true),
            ("東京", "東京駅", false),
            ("東京", "東京。", true),
            ("مرحبا", "مَرْحَبًا", true),
            ("👩‍💻", "hi👩‍💻", true),
            ("👩‍💻", "👩💻", false),
        ] {
            assert_eq!(hit(key, text), expected, "{key} in {text}");
        }
        for empty in ["\u{200b}", "\u{200d}", "\u{feff}", "\u{301}"] {
            assert_eq!(Keyword::parse(empty), None);
        }
    }

    #[test]
    fn keywords_without_content_are_ignored() {
        assert_eq!(Keyword::parse("   "), None);
        assert_eq!(Keyword::parse("!?"), None);
        assert!(!matches_any(&["", " "], "anything"));
        assert!(matches_any(&["", "link"], "the link"));
    }
}
