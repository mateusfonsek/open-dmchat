//! Quick Automation templates and `render(template, toggles, answers) -> flow`
//! (ADR-0005, ADR-0010).
//!
//! A template is a versioned JSON file (`templates/<id>/v<N>.json`) holding:
//!
//! - `toggles`: on/off options; `requires` names toggles that must be on too;
//! - `answers`: typed fields of the form, with defaults whose texts are i18n
//!   keys (`{"i18n": "<key>"}`) resolved from the template's own `i18n` table;
//! - `trigger`: which answers configure the trigger;
//! - `flow`: a flow whose nodes may carry `enabledWhen: "<toggle>"` and whose
//!   texts and buttons may be bound to answers (`{"answer": "<name>"}`).
//!
//! `render` removes the nodes whose toggle is off, rewires every edge that
//! pointed at a removed node to that node's `next`, and fills in the answers.
//! The engine never sees toggles or bindings.

use std::collections::{BTreeMap, BTreeSet};

use dmchat_content::{self as content, ContentError, Unit, Violation};
use dmchat_core::trigger::{CommentTrigger, MAX_KEYWORDS, PostScope, TriggerError};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use uuid::Uuid;

use crate::flow::{self, Flow, Node, NodeId};

/// Languages every template must translate.
pub const LANGUAGES: [&str; 2] = ["en", "pt-BR"];
/// The fallback language.
pub const DEFAULT_LANGUAGE: &str = "en";

pub type Toggles = BTreeMap<String, bool>;
pub type Answers = Map<String, Value>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Template {
    pub id: String,
    pub version: i32,
    /// i18n key of the template's name.
    pub name: String,
    pub trigger: TriggerBinding,
    pub toggles: BTreeMap<String, ToggleSpec>,
    pub answers: BTreeMap<String, AnswerSpec>,
    pub flow: TemplateFlow,
    /// `language -> key -> text`.
    pub i18n: BTreeMap<String, BTreeMap<String, String>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToggleSpec {
    /// i18n key of the toggle's label.
    pub label: String,
    #[serde(default)]
    pub default: bool,
    /// Toggles that must be on for this one to be on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requires: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnswerSpec {
    #[serde(rename = "type")]
    pub kind: AnswerType,
    /// i18n key of the field's label.
    pub label: String,
    /// The answer only matters while this toggle is on.
    #[serde(
        rename = "enabledWhen",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub enabled_when: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_items: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_items: Option<usize>,
    /// Default value; `{"i18n": "<key>"}` objects are replaced by the text in
    /// the owner's language.
    #[serde(default)]
    pub default: Value,
}

/// The shape of an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnswerType {
    /// A string.
    Text,
    /// A list of strings (e.g. public reply variants).
    TextList,
    /// A list of `{"title", "url"}` objects.
    UrlButtons,
    /// A list of keywords.
    Keywords,
    /// `"specific"` or `"any"`.
    PostScope,
    /// A platform media id, or `null`.
    Media,
    Boolean,
}

/// Which answers configure the automation's trigger.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TriggerBinding {
    Comment {
        post_scope: String,
        media_id: String,
        keywords: String,
        exclude_keywords: String,
        include_replies: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TemplateFlow {
    pub start: Option<NodeId>,
    pub nodes: BTreeMap<NodeId, TemplateNode>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TemplateNode {
    /// The node exists only while this toggle is on.
    #[serde(
        rename = "enabledWhen",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub enabled_when: Option<String>,
    /// Bypass a disabled message whose only continuation is a button.
    #[serde(rename = "skipTo", default, skip_serializing_if = "Option::is_none")]
    pub skip_to: Option<NodeId>,
    #[serde(flatten)]
    pub kind: TemplateNodeKind,
}

/// Mirrors [`Node`], with values that may be bound to answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TemplateNodeKind {
    LikeComment {
        next: Option<NodeId>,
    },
    PublicReply {
        variants: Bound<Vec<String>>,
        next: Option<NodeId>,
    },
    SendMessage {
        text: Bound<String>,
        #[serde(default = "no_buttons")]
        buttons: Bound<Vec<flow::Button<Bound<String>>>>,
        next: Option<NodeId>,
    },
    /// A literal condition. It has no single `next`: a condition removed by a
    /// toggle continues at its `skipTo`.
    Condition(flow::Condition),
}

fn no_buttons() -> Bound<Vec<flow::Button<Bound<String>>>> {
    Bound::Literal(Vec::new())
}

impl TemplateNodeKind {
    /// Where a run continues when this node is removed by a toggle.
    pub fn next(&self) -> Option<NodeId> {
        match self {
            Self::LikeComment { next }
            | Self::PublicReply { next, .. }
            | Self::SendMessage { next, .. } => *next,
            Self::Condition(_) => None,
        }
    }

    fn edges(&self) -> Vec<Option<NodeId>> {
        if let Self::Condition(condition) = self {
            return condition.edges();
        }
        let mut edges = vec![self.next()];
        if let Self::SendMessage {
            buttons: Bound::Literal(items),
            ..
        } = self
        {
            for button in items {
                if let flow::ButtonAction::Postback { next } = button.action {
                    edges.push(next);
                }
            }
        }
        edges
    }
}

/// A literal value or a reference to an answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Bound<T> {
    Answer { answer: String },
    Literal(T),
}

/// The part of a list item an [`AnswerError`] is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    Title,
    Url,
}

/// What is wrong with an answer or toggle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    /// Missing or empty.
    Required,
    /// Wrong shape (e.g. a number where text is expected) or nothing usable.
    Invalid,
    TooLong {
        max: usize,
        unit: Unit,
    },
    TooFew {
        min: usize,
    },
    TooMany {
        max: usize,
    },
    /// Not an `https` URL.
    InvalidUrl,
    /// The template has no toggle with this name.
    UnknownToggle,
    UnknownAnswer,
    KeywordConflict,
    /// This toggle is on but needs another toggle that is off.
    Requires,
}

impl From<Violation> for Problem {
    fn from(violation: Violation) -> Self {
        match violation {
            Violation::Empty => Problem::Required,
            Violation::TooLong { max, unit } => Problem::TooLong { max, unit },
            Violation::TooMany { max } => Problem::TooMany { max },
            Violation::InvalidUrl => Problem::InvalidUrl,
        }
    }
}

/// A problem with one form field: an answer or a toggle, optionally one item
/// of a list and one part of that item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnswerError {
    pub field: String,
    pub index: Option<usize>,
    pub part: Option<Part>,
    pub problem: Problem,
}

impl AnswerError {
    fn new(field: &str, problem: Problem) -> Self {
        Self {
            field: field.to_owned(),
            index: None,
            part: None,
            problem,
        }
    }

    fn at(mut self, index: usize) -> Self {
        self.index = Some(index);
        self
    }

    fn part(mut self, part: Part) -> Self {
        self.part = Some(part);
        self
    }
}

impl Template {
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    /// Toggles of a new Quick Automation.
    pub fn default_toggles(&self) -> Toggles {
        self.toggles
            .iter()
            .map(|(name, spec)| (name.clone(), spec.default))
            .collect()
    }

    /// Answers of a new Quick Automation, with default texts in `language`
    /// (falling back to English).
    pub fn default_answers(&self, language: &str) -> Answers {
        self.answers
            .iter()
            .map(|(name, spec)| (name.clone(), self.localize(&spec.default, language)))
            .collect()
    }

    /// Text of an i18n key in `language`, falling back to English.
    pub fn text(&self, key: &str, language: &str) -> Option<&str> {
        [language, DEFAULT_LANGUAGE]
            .iter()
            .find_map(|lang| self.i18n.get(*lang)?.get(key))
            .map(String::as_str)
    }

    fn localize(&self, value: &Value, language: &str) -> Value {
        match value {
            Value::Object(map) => match (map.len(), map.get("i18n")) {
                (1, Some(Value::String(key))) => {
                    Value::String(self.text(key, language).unwrap_or_default().to_owned())
                }
                _ => Value::Object(
                    map.iter()
                        .map(|(k, v)| (k.clone(), self.localize(v, language)))
                        .collect(),
                ),
            },
            Value::Array(items) => {
                Value::Array(items.iter().map(|v| self.localize(v, language)).collect())
            }
            other => other.clone(),
        }
    }

    /// The trigger configured by `answers`, or every problem with them.
    pub fn comment_trigger(&self, answers: &Answers) -> Result<CommentTrigger, Vec<AnswerError>> {
        let TriggerBinding::Comment {
            post_scope,
            media_id,
            keywords,
            exclude_keywords,
            include_replies,
        } = &self.trigger;
        let mut errors = Vec::new();
        let scope = match answers.get(post_scope).and_then(Value::as_str) {
            Some("any") => Some(PostScope::Any),
            Some("specific") => Some(PostScope::Specific {
                media_id: answers
                    .get(media_id)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
            }),
            _ => {
                errors.push(AnswerError::new(post_scope, Problem::Invalid));
                None
            }
        };
        let words = |name: &str, errors: &mut Vec<AnswerError>| match answers.get(name) {
            None | Some(Value::Null) => Vec::new(),
            Some(value) => strings(value).unwrap_or_else(|| {
                errors.push(AnswerError::new(name, Problem::Invalid));
                Vec::new()
            }),
        };
        let trigger = CommentTrigger {
            post_scope: scope.unwrap_or(PostScope::Any),
            keywords: words(keywords, &mut errors),
            exclude_keywords: words(exclude_keywords, &mut errors),
            include_replies: answers
                .get(include_replies)
                .and_then(Value::as_bool)
                .unwrap_or(false),
        };
        if let Err(found) = trigger.validate() {
            errors.extend(found.into_iter().map(|e| match e {
                TriggerError::MissingMedia => AnswerError::new(media_id, Problem::Required),
                TriggerError::NoKeywords => AnswerError::new(keywords, Problem::Required),
                TriggerError::InvalidKeyword(i) => {
                    AnswerError::new(keywords, Problem::Invalid).at(i)
                }
                TriggerError::KeywordConflict(i) => {
                    AnswerError::new(exclude_keywords, Problem::KeywordConflict).at(i)
                }
                TriggerError::InvalidExcludeKeyword(i) => {
                    AnswerError::new(exclude_keywords, Problem::Invalid).at(i)
                }
                TriggerError::TooManyKeywords => {
                    AnswerError::new(keywords, Problem::TooMany { max: MAX_KEYWORDS })
                }
                TriggerError::TooManyExcludeKeywords => {
                    AnswerError::new(exclude_keywords, Problem::TooMany { max: MAX_KEYWORDS })
                }
            }));
        }
        if errors.is_empty() {
            Ok(trigger)
        } else {
            Err(errors)
        }
    }

    fn toggle_on(&self, toggles: &Toggles, name: &str) -> bool {
        toggles
            .get(name)
            .copied()
            .unwrap_or_else(|| self.toggles.get(name).is_some_and(|t| t.default))
    }

    /// Check the wire types before interpreting missing values as defaults.
    /// Disabled answers may be empty, but must still round-trip through the form.
    pub fn validate_form(
        &self,
        toggles: &Map<String, Value>,
        answers: &Answers,
    ) -> Result<Toggles, Vec<AnswerError>> {
        let mut errors = Vec::new();
        let mut parsed = Toggles::new();
        for (name, value) in toggles {
            if !self.toggles.contains_key(name) {
                errors.push(AnswerError::new(name, Problem::UnknownToggle));
            } else if let Some(on) = value.as_bool() {
                parsed.insert(name.clone(), on);
            } else {
                errors.push(AnswerError::new(name, Problem::Invalid));
            }
        }
        let TriggerBinding::Comment {
            exclude_keywords,
            include_replies,
            ..
        } = &self.trigger;
        for (name, value) in answers {
            let Some(spec) = self.answers.get(name) else {
                errors.push(AnswerError::new(name, Problem::UnknownAnswer));
                continue;
            };
            // Optional settings use their missing-answer defaults for null.
            let disabled = spec
                .enabled_when
                .as_ref()
                .is_some_and(|t| !self.toggle_on(&parsed, t));
            if value.is_null() && (name == exclude_keywords || name == include_replies || disabled)
            {
                continue;
            }
            if check_shape(spec, value).is_err() || contains_nul(value) {
                errors.push(AnswerError::new(name, Problem::Invalid));
            }
        }
        if errors.is_empty() {
            Ok(parsed)
        } else {
            Err(errors)
        }
    }

    /// Structural checks run in CI over every template file: toggles,
    /// bindings, edges and translations are consistent.
    pub fn check(&self) -> Result<(), Vec<String>> {
        let mut errors = Vec::new();
        let toggle = |name: &str, errors: &mut Vec<String>, place: &str| {
            if !self.toggles.contains_key(name) {
                errors.push(format!("{place}: unknown toggle {name:?}"));
            }
        };
        let mut keys: Vec<(String, String)> = vec![("name".into(), self.name.clone())];
        for (name, spec) in &self.toggles {
            keys.push((format!("toggle {name}"), spec.label.clone()));
            for required in &spec.requires {
                if required == name {
                    errors.push(format!("toggle {name} requires itself"));
                }
                toggle(required, &mut errors, &format!("toggle {name}"));
            }
        }
        for (name, spec) in &self.answers {
            keys.push((format!("answer {name}"), spec.label.clone()));
            collect_i18n(&spec.default, &format!("answer {name} default"), &mut keys);
            if let Some(t) = &spec.enabled_when {
                toggle(t, &mut errors, &format!("answer {name}"));
            }
            for language in LANGUAGES {
                if let Err(problem) = check_shape(spec, &self.localize(&spec.default, language)) {
                    errors.push(format!("answer {name} default ({language}): {problem}"));
                }
            }
        }
        let TriggerBinding::Comment {
            post_scope,
            media_id,
            keywords,
            exclude_keywords,
            include_replies,
        } = &self.trigger;
        for (answer, kind) in [
            (post_scope, AnswerType::PostScope),
            (media_id, AnswerType::Media),
            (keywords, AnswerType::Keywords),
            (exclude_keywords, AnswerType::Keywords),
            (include_replies, AnswerType::Boolean),
        ] {
            self.check_binding(answer, kind, "trigger", &mut errors);
        }
        if let Some(start) = self.flow.start
            && !self.flow.nodes.contains_key(&start)
        {
            errors.push(format!("flow start {start} does not exist"));
        }
        for (id, node) in &self.flow.nodes {
            let place = format!("node {id}");
            if let Some(t) = &node.enabled_when {
                toggle(t, &mut errors, &place);
            }
            for to in node
                .kind
                .edges()
                .into_iter()
                .chain([node.skip_to])
                .flatten()
            {
                if !self.flow.nodes.contains_key(&to) {
                    errors.push(format!("{place}: edge to missing node {to}"));
                }
            }
            match &node.kind {
                TemplateNodeKind::LikeComment { .. } => {}
                TemplateNodeKind::Condition(condition) => {
                    if node.enabled_when.is_some() && node.skip_to.is_none() {
                        errors.push(format!("{place}: a toggled condition needs skipTo"));
                    }
                    if condition
                        .visit_limit
                        .as_ref()
                        .is_some_and(|l| l.max_visits == 0)
                    {
                        errors.push(format!("{place}: visit limit allows no visit"));
                    }
                }
                TemplateNodeKind::PublicReply { variants, .. } => {
                    if let Bound::Answer { answer } = variants {
                        self.check_binding(answer, AnswerType::TextList, &place, &mut errors);
                    }
                }
                TemplateNodeKind::SendMessage { text, buttons, .. } => {
                    if let Bound::Answer { answer } = text {
                        self.check_binding(answer, AnswerType::Text, &place, &mut errors);
                    }
                    if let Bound::Answer { answer } = buttons {
                        self.check_binding(answer, AnswerType::UrlButtons, &place, &mut errors);
                    } else if let Bound::Literal(items) = buttons {
                        for b in items {
                            if let Bound::Answer { answer } = &b.title {
                                self.check_binding(answer, AnswerType::Text, &place, &mut errors);
                            }
                        }
                    }
                }
            }
        }
        for language in LANGUAGES {
            for (place, key) in &keys {
                if !self.i18n.get(language).is_some_and(|t| t.contains_key(key)) {
                    errors.push(format!("{place}: i18n key {key:?} missing in {language}"));
                }
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }

    fn check_binding(&self, answer: &str, kind: AnswerType, place: &str, errors: &mut Vec<String>) {
        match self.answers.get(answer) {
            None => errors.push(format!("{place}: unknown answer {answer:?}")),
            Some(spec) if spec.kind != kind => errors.push(format!(
                "{place}: answer {answer:?} is {:?}, expected {kind:?}",
                spec.kind
            )),
            Some(_) => {}
        }
    }
}

fn collect_i18n(value: &Value, place: &str, keys: &mut Vec<(String, String)>) {
    match value {
        Value::Object(map) => {
            if let (1, Some(Value::String(key))) = (map.len(), map.get("i18n")) {
                keys.push((place.to_owned(), key.clone()));
            } else {
                map.values().for_each(|v| collect_i18n(v, place, keys));
            }
        }
        Value::Array(items) => items.iter().for_each(|v| collect_i18n(v, place, keys)),
        _ => {}
    }
}

fn strings(value: &Value) -> Option<Vec<String>> {
    value
        .as_array()?
        .iter()
        .map(|v| v.as_str().map(str::to_owned))
        .collect()
}

/// Whether any string or key in `value` has a NUL, which Postgres cannot store.
pub fn contains_nul(value: &Value) -> bool {
    match value {
        Value::String(s) => s.contains('\0'),
        Value::Array(items) => items.iter().any(contains_nul),
        Value::Object(fields) => fields
            .iter()
            .any(|(key, v)| key.contains('\0') || contains_nul(v)),
        _ => false,
    }
}

/// Checks that a value has the answer's shape (not its content limits).
fn check_shape(spec: &AnswerSpec, value: &Value) -> Result<(), &'static str> {
    let ok = match spec.kind {
        AnswerType::Text => value.is_string(),
        AnswerType::TextList | AnswerType::Keywords => strings(value).is_some(),
        AnswerType::UrlButtons => url_buttons(value).is_some(),
        AnswerType::PostScope => matches!(value.as_str(), Some("specific" | "any")),
        AnswerType::Media => value.is_null() || value.is_string(),
        AnswerType::Boolean => value.is_boolean(),
    };
    if ok { Ok(()) } else { Err("wrong shape") }
}

fn url_buttons(value: &Value) -> Option<Vec<(String, String)>> {
    value
        .as_array()?
        .iter()
        .map(|item| {
            Some((
                item.get("title")?.as_str()?.to_owned(),
                item.get("url")?.as_str()?.to_owned(),
            ))
        })
        .collect()
}

/// Id of the `index`-th answer-bound button of a node: stable across renders.
fn button_id(node: NodeId, index: usize) -> Uuid {
    Uuid::new_v5(&node, format!("button:{index}").as_bytes())
}

/// Renders the flow of a Quick Automation (ADR-0005). Returns every problem
/// with the toggles and with the answers the enabled steps use, each tied to
/// its form field.
pub fn render(
    template: &Template,
    toggles: &Toggles,
    answers: &Answers,
) -> Result<Flow, Vec<AnswerError>> {
    let mut errors = Vec::new();
    for name in toggles.keys() {
        if !template.toggles.contains_key(name) {
            errors.push(AnswerError::new(name, Problem::UnknownToggle));
        }
    }
    let on = |name: &str| template.toggle_on(toggles, name);
    for (name, spec) in &template.toggles {
        if on(name) && spec.requires.iter().any(|r| !on(r)) {
            errors.push(AnswerError::new(name, Problem::Requires));
        }
    }
    let enabled = |id: &NodeId| {
        template
            .flow
            .nodes
            .get(id)
            .is_some_and(|n| n.enabled_when.as_deref().is_none_or(on))
    };
    // Follows removed nodes to the first enabled one.
    let rewire = |mut target: Option<NodeId>| {
        let mut seen = BTreeSet::new();
        while let Some(id) = target {
            if enabled(&id) || !seen.insert(id) {
                break;
            }
            target = template
                .flow
                .nodes
                .get(&id)
                .and_then(|n| n.skip_to.or(n.kind.next()));
        }
        target.filter(|id| enabled(id))
    };

    let mut nodes = BTreeMap::new();
    for (id, node) in &template.flow.nodes {
        if !enabled(id) {
            continue;
        }
        let mut resolved = match &node.kind {
            TemplateNodeKind::LikeComment { next } => Node::LikeComment { next: *next },
            TemplateNodeKind::PublicReply { variants, next } => {
                let variants = match variants {
                    Bound::Literal(items) => items.clone(),
                    Bound::Answer { answer } => {
                        let items = match answers.get(answer) {
                            None => Vec::new(),
                            Some(value) => strings(value).unwrap_or_else(|| {
                                errors.push(AnswerError::new(answer, Problem::Invalid));
                                Vec::new()
                            }),
                        };
                        check_count(template, answer, items.len(), &mut errors);
                        for (index, text) in items.iter().enumerate() {
                            if let Err(violation) = content::validate_instagram_public_reply(text) {
                                errors.push(AnswerError::new(answer, violation.into()).at(index));
                            }
                        }
                        items
                    }
                };
                Node::PublicReply {
                    variants,
                    next: *next,
                }
            }
            TemplateNodeKind::SendMessage {
                text,
                buttons,
                next,
            } => resolve_message(template, answers, *id, text, buttons, *next, &mut errors),
            TemplateNodeKind::Condition(condition) => Node::Condition(condition.clone()),
        };
        for edge in resolved.edges_mut() {
            *edge = rewire(*edge);
        }
        nodes.insert(*id, resolved);
    }
    let flow = Flow {
        start: rewire(template.flow.start),
        nodes,
    };
    dedup(&mut errors);
    if errors.is_empty() {
        Ok(flow)
    } else {
        Err(errors)
    }
}

fn dedup(errors: &mut Vec<AnswerError>) {
    let mut seen = Vec::new();
    errors.retain(|e| {
        if seen.contains(e) {
            false
        } else {
            seen.push(e.clone());
            true
        }
    });
}

fn check_count(template: &Template, answer: &str, count: usize, errors: &mut Vec<AnswerError>) {
    if let Some(spec) = template.answers.get(answer) {
        if let Some(min) = spec.min_items
            && count < min
        {
            errors.push(AnswerError::new(answer, Problem::TooFew { min }));
        }
        if let Some(max) = spec.max_items
            && count > max
        {
            errors.push(AnswerError::new(answer, Problem::TooMany { max }));
        }
    }
}

fn resolve_message(
    template: &Template,
    answers: &Answers,
    id: NodeId,
    text: &Bound<String>,
    buttons: &Bound<Vec<flow::Button<Bound<String>>>>,
    next: Option<NodeId>,
    errors: &mut Vec<AnswerError>,
) -> Node {
    let text_field = match text {
        Bound::Answer { answer } => Some(answer.as_str()),
        Bound::Literal(_) => None,
    };
    let buttons_field = match buttons {
        Bound::Answer { answer } => Some(answer.as_str()),
        Bound::Literal(_) => None,
    };
    let mut resolve_text = |text: &Bound<String>| match text {
        Bound::Literal(text) => text.clone(),
        Bound::Answer { answer } => match answers.get(answer) {
            Some(Value::String(text)) => text.clone(),
            None | Some(Value::Null) => String::new(),
            Some(_) => {
                errors.push(AnswerError::new(answer, Problem::Invalid));
                String::new()
            }
        },
    };
    let text = resolve_text(text);
    let mut title_fields = Vec::new();
    let buttons = match buttons {
        Bound::Literal(buttons) => buttons
            .iter()
            .map(|b| {
                title_fields.push(match &b.title {
                    Bound::Answer { answer } => Some(answer.as_str()),
                    _ => None,
                });
                flow::Button {
                    id: b.id,
                    title: resolve_text(&b.title),
                    action: b.action.clone(),
                }
            })
            .collect(),
        Bound::Answer { answer } => {
            let value = answers.get(answer).cloned().unwrap_or(Value::Array(vec![]));
            match url_buttons(&value) {
                None => {
                    errors.push(AnswerError::new(answer, Problem::Invalid));
                    Vec::new()
                }
                Some(items) => {
                    check_count(template, answer, items.len(), errors);
                    items
                        .into_iter()
                        .enumerate()
                        .map(|(index, (title, url))| flow::Button {
                            id: button_id(id, index),
                            title,
                            action: flow::ButtonAction::Url { url },
                        })
                        .collect()
                }
            }
        }
    };
    let step = flow::SendMessage {
        text,
        buttons,
        next,
    };
    if let Err(found) = content::validate_instagram(&step.message(|_| String::new())) {
        for ContentError { field, violation } in found {
            let problem = Problem::from(violation);
            let error = match field {
                content::Field::Text => text_field.map(|f| AnswerError::new(f, problem)),
                content::Field::Buttons => buttons_field.map(|f| AnswerError::new(f, problem)),
                content::Field::ButtonTitle(i) => match title_fields.get(i) {
                    Some(Some(field)) => Some(AnswerError::new(field, problem)),
                    _ => {
                        buttons_field.map(|f| AnswerError::new(f, problem).at(i).part(Part::Title))
                    }
                },
                content::Field::ButtonUrl(i) => {
                    buttons_field.map(|f| AnswerError::new(f, problem).at(i).part(Part::Url))
                }
            };
            // A literal that breaks the limits is a template bug, caught by
            // the template checks; it has no form field to report on.
            errors.extend(error);
        }
    }
    Node::SendMessage(step)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const A: &str = "00000000-0000-0000-0000-00000000000a";
    const B: &str = "00000000-0000-0000-0000-00000000000b";
    const C: &str = "00000000-0000-0000-0000-00000000000c";

    fn id(s: &str) -> Uuid {
        s.parse().unwrap()
    }

    /// welcome (toggle) -> follow (toggle, requires welcome) -> link
    fn template() -> Template {
        serde_json::from_value(json!({
            "id": "sample",
            "version": 1,
            "name": "sample.name",
            "trigger": {
                "type": "comment",
                "post_scope": "post_scope",
                "media_id": "media_id",
                "keywords": "keywords",
                "exclude_keywords": "exclude_keywords",
                "include_replies": "include_replies"
            },
            "toggles": {
                "welcome": {"label": "sample.welcome"},
                "follow": {"label": "sample.follow", "requires": ["welcome"]}
            },
            "answers": {
                "post_scope": {"type": "post_scope", "label": "sample.scope", "default": "specific"},
                "media_id": {"type": "media", "label": "sample.media", "default": null},
                "keywords": {"type": "keywords", "label": "sample.keywords", "default": []},
                "exclude_keywords": {"type": "keywords", "label": "sample.keywords", "default": []},
                "include_replies": {"type": "boolean", "label": "sample.replies", "default": false},
                "welcome_text": {"type": "text", "label": "sample.welcome", "enabledWhen": "welcome",
                                 "default": {"i18n": "sample.welcome_text"}},
                "link_text": {"type": "text", "label": "sample.link", "default": {"i18n": "sample.link_text"}},
                "link_buttons": {"type": "url_buttons", "label": "sample.link", "min_items": 1, "max_items": 3,
                                 "default": [{"title": {"i18n": "sample.open"}, "url": ""}]}
            },
            "flow": {
                "start": A,
                "nodes": {
                    A: {"type": "send_message", "enabledWhen": "welcome",
                        "text": {"answer": "welcome_text"}, "next": B},
                    B: {"type": "send_message", "enabledWhen": "follow",
                        "text": "Please follow us", "next": C},
                    C: {"type": "send_message", "text": {"answer": "link_text"},
                        "buttons": {"answer": "link_buttons"}, "next": null}
                }
            },
            "i18n": {
                "en": {"sample.name": "Sample", "sample.welcome": "Welcome", "sample.follow": "Follow",
                       "sample.scope": "Post", "sample.media": "Post", "sample.keywords": "Keywords",
                       "sample.replies": "Replies", "sample.link": "Link",
                       "sample.welcome_text": "Hi!", "sample.link_text": "Here it is", "sample.open": "Open"},
                "pt-BR": {"sample.name": "Exemplo", "sample.welcome": "Boas-vindas", "sample.follow": "Seguir",
                          "sample.scope": "Post", "sample.media": "Post", "sample.keywords": "Palavras",
                          "sample.replies": "Respostas", "sample.link": "Link",
                          "sample.welcome_text": "Oi!", "sample.link_text": "Aqui está", "sample.open": "Abrir"}
            }
        }))
        .unwrap()
    }

    fn answers() -> Answers {
        let mut a = template().default_answers("en");
        a.insert(
            "link_buttons".into(),
            json!([{"title": "Open", "url": "https://example.com"}]),
        );
        a
    }

    fn toggles(pairs: &[(&str, bool)]) -> Toggles {
        pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
    }

    fn text_of(flow: &Flow, node: &str) -> String {
        match &flow.nodes[&id(node)] {
            Node::SendMessage(m) => m.text.clone(),
            _ => panic!("expected message"),
        }
    }

    fn next_of(flow: &Flow, node: &str) -> Option<NodeId> {
        flow.nodes[&id(node)].edges()[0]
    }

    #[test]
    fn the_sample_template_passes_the_checks() {
        assert_eq!(template().check(), Ok(()));
    }

    #[test]
    fn defaults_are_localised_with_english_fallback() {
        let t = template();
        assert_eq!(t.default_answers("pt-BR")["link_text"], "Aqui está");
        assert_eq!(t.default_answers("fr")["link_text"], "Here it is");
        assert_eq!(
            t.default_answers("pt-BR")["link_buttons"],
            json!([{"title": "Abrir", "url": ""}])
        );
        assert_eq!(
            t.default_toggles(),
            toggles(&[("follow", false), ("welcome", false)])
        );
    }

    #[test]
    fn all_toggles_on_keeps_every_step_in_order() {
        let flow = render(
            &template(),
            &toggles(&[("welcome", true), ("follow", true)]),
            &answers(),
        )
        .unwrap();
        assert_eq!(flow.start, Some(id(A)));
        assert_eq!(next_of(&flow, A), Some(id(B)));
        assert_eq!(next_of(&flow, B), Some(id(C)));
        assert_eq!(text_of(&flow, A), "Hi!");
        assert_eq!(flow.validate(crate::FlowOrigin::Comment), Ok(()));
    }

    #[test]
    fn a_postback_bypasses_a_disabled_target_without_advancing_the_message() {
        let mut t = template();
        let TemplateNodeKind::SendMessage { buttons, next, .. } =
            &mut t.flow.nodes.get_mut(&id(A)).unwrap().kind
        else {
            panic!("expected message")
        };
        *buttons = Bound::Literal(vec![flow::Button {
            id: button_id(id(A), 0),
            title: Bound::Literal("Continue".into()),
            action: flow::ButtonAction::Postback { next: Some(id(B)) },
        }]);
        *next = None;
        let flow = render(&t, &toggles(&[("welcome", true)]), &answers()).unwrap();
        assert_eq!(flow.nodes[&id(A)].edges(), vec![None, Some(id(C))]);
    }

    #[test]
    fn a_removed_middle_step_is_bypassed() {
        let flow = render(&template(), &toggles(&[("welcome", true)]), &answers()).unwrap();
        assert_eq!(flow.nodes.len(), 2);
        assert_eq!(next_of(&flow, A), Some(id(C)));
    }

    #[test]
    fn removed_leading_steps_move_the_start() {
        let flow = render(&template(), &Toggles::new(), &answers()).unwrap();
        assert_eq!(flow.start, Some(id(C)));
        assert_eq!(flow.nodes.keys().collect::<Vec<_>>(), [&id(C)]);
        let Node::SendMessage(link) = &flow.nodes[&id(C)] else {
            panic!("expected link")
        };
        assert_eq!(link.text, "Here it is");
        assert_eq!(link.buttons.len(), 1);
        assert_eq!(link.buttons[0].id, button_id(id(C), 0));
        // Rendering is reproducible: button ids do not change.
        assert_eq!(
            render(&template(), &Toggles::new(), &answers()).unwrap(),
            flow
        );
    }

    #[test]
    fn answers_of_removed_steps_are_not_validated() {
        let mut a = answers();
        a.insert("welcome_text".into(), json!(""));
        assert!(render(&template(), &Toggles::new(), &a).is_ok());
        let errors = render(&template(), &toggles(&[("welcome", true)]), &a).unwrap_err();
        assert_eq!(
            errors,
            [AnswerError::new("welcome_text", Problem::Required)]
        );
    }

    #[test]
    fn a_toggle_whose_requirement_is_off_is_rejected() {
        let errors = render(&template(), &toggles(&[("follow", true)]), &answers()).unwrap_err();
        assert_eq!(errors, [AnswerError::new("follow", Problem::Requires)]);
        let errors = render(&template(), &toggles(&[("unknown", true)]), &answers()).unwrap_err();
        assert_eq!(
            errors,
            [AnswerError::new("unknown", Problem::UnknownToggle)]
        );
    }

    #[test]
    fn content_limits_are_reported_on_their_form_fields() {
        let mut a = answers();
        a.insert("link_text".into(), json!("a".repeat(641)));
        a.insert(
            "link_buttons".into(),
            json!([
                {"title": "x".repeat(21), "url": "https://example.com"},
                {"title": "ok", "url": "ftp://example.com"},
                {"title": "ok", "url": "https://example.com"},
                {"title": "ok", "url": "https://example.com"}
            ]),
        );
        let errors = render(&template(), &Toggles::new(), &a).unwrap_err();
        assert_eq!(
            errors,
            [
                AnswerError::new("link_buttons", Problem::TooMany { max: 3 }),
                AnswerError::new(
                    "link_text",
                    Problem::TooLong {
                        max: 640,
                        unit: Unit::Chars
                    }
                ),
                AnswerError::new(
                    "link_buttons",
                    Problem::TooLong {
                        max: 20,
                        unit: Unit::Chars
                    }
                )
                .at(0)
                .part(Part::Title),
                AnswerError::new("link_buttons", Problem::InvalidUrl)
                    .at(1)
                    .part(Part::Url),
            ]
        );
        a.insert("link_buttons".into(), json!([]));
        a.insert("link_text".into(), json!("é".repeat(600)));
        assert_eq!(
            render(&template(), &Toggles::new(), &a).unwrap_err(),
            [
                AnswerError::new("link_buttons", Problem::TooFew { min: 1 }),
                AnswerError::new(
                    "link_text",
                    Problem::TooLong {
                        max: 1000,
                        unit: Unit::Bytes
                    }
                ),
            ]
        );
        a.insert("link_buttons".into(), json!("nope"));
        assert!(
            render(&template(), &Toggles::new(), &a)
                .unwrap_err()
                .contains(&AnswerError::new("link_buttons", Problem::Invalid))
        );
    }

    #[test]
    fn trigger_comes_from_its_answers() {
        let t = template();
        let mut a = answers();
        assert_eq!(
            t.comment_trigger(&a).unwrap_err(),
            [
                AnswerError::new("media_id", Problem::Required),
                AnswerError::new("keywords", Problem::Required),
            ]
        );
        a.insert("post_scope".into(), json!("any"));
        a.insert("keywords".into(), json!(["link", "?"]));
        assert_eq!(
            t.comment_trigger(&a).unwrap_err(),
            [AnswerError::new("keywords", Problem::Invalid).at(1)]
        );
        a.insert("post_scope".into(), json!("specific"));
        a.insert("media_id".into(), json!("m1"));
        a.insert("keywords".into(), json!(["link"]));
        assert_eq!(
            t.comment_trigger(&a).unwrap(),
            CommentTrigger {
                post_scope: PostScope::Specific {
                    media_id: "m1".into()
                },
                keywords: vec!["link".into()],
                exclude_keywords: vec![],
                include_replies: false,
            }
        );
        a.insert("post_scope".into(), json!("somewhere"));
        assert!(
            t.comment_trigger(&a)
                .unwrap_err()
                .contains(&AnswerError::new("post_scope", Problem::Invalid))
        );
    }

    #[test]
    fn checks_catch_broken_templates() {
        let mut t = template();
        t.toggles.get_mut("follow").unwrap().requires = vec!["nope".into()];
        t.flow.start = Some(Uuid::nil());
        t.i18n.get_mut("pt-BR").unwrap().remove("sample.open");
        let TemplateNodeKind::SendMessage { text, .. } =
            &mut t.flow.nodes.get_mut(&id(C)).unwrap().kind
        else {
            panic!("expected link")
        };
        *text = Bound::Answer {
            answer: "link_buttons".into(),
        };
        let errors = t.check().unwrap_err();
        assert_eq!(errors.len(), 4, "{errors:#?}");
    }
}
