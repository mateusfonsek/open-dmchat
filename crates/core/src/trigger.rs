//! Triggers: rules that start a run when a matching event happens.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::keyword::{self, Keyword};

/// Which posts a comment trigger listens to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "scope", rename_all = "snake_case")]
pub enum PostScope {
    /// One post, by its platform media id.
    Specific { media_id: String },
    /// Every post of the Instagram account.
    Any,
}

/// The settings of a comment trigger.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommentTrigger {
    pub post_scope: PostScope,
    /// At least one must match (see [`keyword`]).
    pub keywords: Vec<String>,
    /// None may match: an exclude keyword stops the trigger even when a
    /// keyword matches.
    #[serde(default)]
    pub exclude_keywords: Vec<String>,
    /// When false (the default) only root comments trigger; replies inside
    /// another comment's thread are ignored.
    #[serde(default)]
    pub include_replies: bool,
}

/// A comment as the routing policy sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comment {
    pub media_id: String,
    pub text: String,
    /// The comment replies to another comment (it has a parent).
    pub is_reply: bool,
}

/// The most keywords, and the most exclude keywords, new settings may have.
/// Far more than a person would type; it bounds the work of comparing them.
/// Triggers published before the cap keep matching with all of theirs.
pub const MAX_KEYWORDS: usize = 100;

/// Why a trigger's settings are unusable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TriggerError {
    /// No keyword with something to match.
    NoKeywords,
    /// The keyword at this index has nothing to match (only punctuation).
    InvalidKeyword(usize),
    /// The exclude keyword at this index has nothing to match.
    InvalidExcludeKeyword(usize),
    /// A keyword would always be excluded.
    KeywordConflict(usize),
    /// More than [`MAX_KEYWORDS`] keywords.
    TooManyKeywords,
    /// More than [`MAX_KEYWORDS`] exclude keywords.
    TooManyExcludeKeywords,
    /// A specific-post scope without a media id.
    MissingMedia,
}

impl CommentTrigger {
    /// Every problem with these settings. While a list is over the cap, the
    /// items of both are not checked.
    pub fn validate(&self) -> Result<(), Vec<TriggerError>> {
        let mut errors = Vec::new();
        if let PostScope::Specific { media_id } = &self.post_scope
            && media_id.trim().is_empty()
        {
            errors.push(TriggerError::MissingMedia);
        }
        if self.keywords.is_empty() {
            errors.push(TriggerError::NoKeywords);
        }
        let checked = errors.len();
        if self.keywords.len() > MAX_KEYWORDS {
            errors.push(TriggerError::TooManyKeywords);
        }
        if self.exclude_keywords.len() > MAX_KEYWORDS {
            errors.push(TriggerError::TooManyExcludeKeywords);
        }
        if errors.len() > checked {
            return Err(errors);
        }
        // Narrow phrase checks to keywords containing the first word.
        // Always let the routing matcher decide, including for mixed emoji and text.
        let mut by_word = std::collections::HashMap::<String, Vec<&str>>::new();
        let mut included = std::collections::HashSet::new();
        for (index, raw) in self.keywords.iter().enumerate() {
            let Some(keyword) = Keyword::parse(raw) else {
                errors.push(TriggerError::InvalidKeyword(index));
                continue;
            };
            if included.insert(raw.as_str())
                && let Keyword::Words(words) = keyword
            {
                for word in words.into_iter().collect::<std::collections::HashSet<_>>() {
                    by_word.entry(word).or_default().push(raw);
                }
            }
        }
        for (index, raw) in self.exclude_keywords.iter().enumerate() {
            let Some(excluded) = Keyword::parse(raw) else {
                errors.push(TriggerError::InvalidExcludeKeyword(index));
                continue;
            };
            let conflict = match &excluded {
                Keyword::Words(words) => by_word
                    .get(&words[0])
                    .is_some_and(|candidates| candidates.iter().any(|text| excluded.matches(text))),
                Keyword::Symbols(_) => included.iter().any(|text| excluded.matches(text)),
            };
            if conflict {
                errors.push(TriggerError::KeywordConflict(index));
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }

    /// Whether `comment` fires this trigger.
    pub fn matches(&self, comment: &Comment) -> bool {
        if comment.is_reply && !self.include_replies {
            return false;
        }
        if let PostScope::Specific { media_id } = &self.post_scope
            && *media_id != comment.media_id
        {
            return false;
        }
        keyword::matches_any(&self.keywords, &comment.text)
            && !keyword::matches_any(&self.exclude_keywords, &comment.text)
    }
}

/// A trigger of an active automation, as handed to [`crate::route::route`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveTrigger {
    pub trigger_id: Uuid,
    pub automation_id: Uuid,
    pub trigger: CommentTrigger,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trigger(scope: PostScope) -> CommentTrigger {
        CommentTrigger {
            post_scope: scope,
            keywords: vec!["link".into()],
            exclude_keywords: vec![],
            include_replies: false,
        }
    }

    fn comment(media: &str, text: &str) -> Comment {
        Comment {
            media_id: media.into(),
            text: text.into(),
            is_reply: false,
        }
    }

    #[test]
    fn specific_scope_only_matches_its_post() {
        let t = trigger(PostScope::Specific {
            media_id: "m1".into(),
        });
        assert!(t.matches(&comment("m1", "Link please")));
        assert!(!t.matches(&comment("m2", "Link please")));
        assert!(!t.matches(&comment("m1", "linkedin")));
    }

    #[test]
    fn any_scope_matches_every_post() {
        let t = trigger(PostScope::Any);
        assert!(t.matches(&comment("m1", "link")));
        assert!(t.matches(&comment("m2", "LINK")));
    }

    #[test]
    fn replies_only_match_when_included() {
        let mut t = trigger(PostScope::Any);
        let reply = Comment {
            is_reply: true,
            ..comment("m1", "link")
        };
        assert!(!t.matches(&reply));
        t.include_replies = true;
        assert!(t.matches(&reply));
    }

    #[test]
    fn exclude_keywords_win() {
        let mut t = trigger(PostScope::Any);
        t.exclude_keywords = vec!["no link".into()];
        assert!(t.matches(&comment("m1", "link")));
        assert!(!t.matches(&comment("m1", "No link please")));
    }

    #[test]
    fn validation_reports_every_problem() {
        let t = CommentTrigger {
            post_scope: PostScope::Specific {
                media_id: " ".into(),
            },
            keywords: vec![],
            exclude_keywords: vec!["?".into()],
            include_replies: false,
        };
        assert_eq!(
            t.validate(),
            Err(vec![
                TriggerError::MissingMedia,
                TriggerError::NoKeywords,
                TriggerError::InvalidExcludeKeyword(0)
            ])
        );
        let mut t = trigger(PostScope::Any);
        t.keywords.push("!!".into());
        assert_eq!(t.validate(), Err(vec![TriggerError::InvalidKeyword(1)]));
        assert_eq!(trigger(PostScope::Any).validate(), Ok(()));
    }

    #[test]
    fn lists_are_capped_and_an_oversized_one_is_reported_once() {
        let words = |n: usize| (0..n).map(|i| format!("word{i}")).collect::<Vec<_>>();
        let mut t = trigger(PostScope::Any);
        t.keywords = words(MAX_KEYWORDS);
        t.exclude_keywords = vec!["no".into(); MAX_KEYWORDS];
        assert_eq!(t.validate(), Ok(()));

        // Items are not checked one by one: these would all conflict.
        t.keywords = words(MAX_KEYWORDS + 1);
        t.exclude_keywords = t.keywords.clone();
        assert_eq!(
            t.validate(),
            Err(vec![
                TriggerError::TooManyKeywords,
                TriggerError::TooManyExcludeKeywords
            ])
        );
        // The cap is for new settings: a trigger over it still matches.
        t.exclude_keywords.clear();
        assert!(t.matches(&comment("m1", "word100")));
    }
}
