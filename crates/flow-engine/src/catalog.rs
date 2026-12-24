//! The templates shipped with DMChat (`templates/<id>/v<N>.json`, ADR-0010),
//! embedded at compile time and seeded into the database at startup.
//!
//! Adding a template version: add the file and a line to [`FILES`]. A
//! released version is never edited; publish a new version instead.

use crate::template::Template;

/// `(template id, version, JSON)` of every shipped template version.
pub const FILES: &[(&str, i32, &str)] = &[(
    "comment-to-dm-link",
    1,
    include_str!("../../../templates/comment-to-dm-link/v1.json"),
)];

/// Every shipped template, parsed.
///
/// Panics on an invalid file: the tests below make that a CI failure.
pub fn all() -> Vec<Template> {
    FILES
        .iter()
        .map(|(id, version, json)| {
            Template::from_json(json)
                .unwrap_or_else(|e| panic!("template {id} v{version} is invalid: {e}"))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::template::{Toggles, render};

    /// Automations are rendered again from the version they were created with,
    /// so a released file never changes (ADR-0010). To change a template, add
    /// the next version and its checksum here.
    #[test]
    fn released_versions_are_frozen() {
        use sha2::{Digest, Sha256};
        const RELEASED: [(&str, &str); 1] = [(
            include_str!("../../../templates/comment-to-dm-link/v1.json"),
            "c97a8acdf0b427ba36ef55aaa449dd926874f63b93ee9b50aa597cfdab60045b",
        )];
        for (file, checksum) in RELEASED {
            assert_eq!(hex::encode(Sha256::digest(file)), checksum);
        }
    }

    #[test]
    fn every_template_file_is_in_the_catalogue_and_passes_the_checks() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../templates");
        let mut on_disk = Vec::new();
        for dir in std::fs::read_dir(&root).unwrap() {
            let dir = dir.unwrap();
            for file in std::fs::read_dir(dir.path()).unwrap() {
                let name = file.unwrap().file_name().into_string().unwrap();
                let version: i32 = name
                    .strip_prefix('v')
                    .and_then(|n| n.strip_suffix(".json"))
                    .and_then(|n| n.parse().ok())
                    .unwrap_or_else(|| panic!("unexpected template file {name}"));
                on_disk.push((dir.file_name().into_string().unwrap(), version));
            }
        }
        on_disk.sort();
        let mut listed: Vec<_> = FILES
            .iter()
            .map(|(id, v, _)| (id.to_string(), *v))
            .collect();
        listed.sort();
        assert_eq!(on_disk, listed, "templates on disk and in FILES differ");

        for ((id, version, _), template) in FILES.iter().zip(all()) {
            assert_eq!((template.id.as_str(), template.version), (*id, *version));
            assert_eq!(template.check(), Ok(()), "{id} v{version}");
        }
    }

    #[test]
    fn welcome_limits_are_reported_on_the_bound_fields() {
        let template = all().remove(0);
        let mut answers = template.default_answers("en");
        answers.insert(
            "link_buttons".into(),
            serde_json::json!([{"title":"Open","url":"https://example.com"}]),
        );
        answers.insert("welcome_text".into(), serde_json::json!("a".repeat(641)));
        answers.insert(
            "welcome_button_title".into(),
            serde_json::json!("📩".repeat(21)),
        );
        let toggles = Toggles::from([("welcome_message".into(), true)]);
        let errors = render(&template, &toggles, &answers).unwrap_err();
        assert_eq!(
            errors.iter().map(|e| e.field.as_str()).collect::<Vec<_>>(),
            ["welcome_text", "welcome_button_title"]
        );
        assert!(render(&template, &Toggles::new(), &answers).is_ok());
    }

    #[test]
    fn comment_to_dm_link_renders_the_link_message_with_every_toggle_off() {
        let template = all().into_iter().next().unwrap();
        let mut answers = template.default_answers("pt-BR");
        assert_eq!(answers["link_text"], "Aqui está o link que você pediu 👇");
        answers.insert(
            "link_buttons".into(),
            serde_json::json!([{"title": "Abrir link", "url": "https://example.com"}]),
        );
        let flow = render(&template, &template.default_toggles(), &answers).unwrap();
        assert_eq!(flow.nodes.len(), 1);
        assert_eq!(flow.validate(crate::FlowOrigin::Comment), Ok(()));
        // Toggles are all off by default; the default answers use the link only.
        assert!(template.default_toggles().values().all(|on| !on));
        assert!(render(&template, &Toggles::new(), &answers).is_ok());
    }
    fn link_answers(language: &str) -> (Template, crate::template::Answers) {
        let template = all().remove(0);
        let mut answers = template.default_answers(language);
        answers.insert(
            "link_buttons".into(),
            serde_json::json!([{"title": "Open", "url": "https://example.com"}]),
        );
        (template, answers)
    }

    fn postback_target(node: &crate::Node) -> Option<crate::NodeId> {
        let crate::Node::SendMessage(m) = node else {
            panic!("expected a message")
        };
        match &m.buttons[0].action {
            crate::flow::ButtonAction::Postback { next } => *next,
            other => panic!("expected a postback, got {other:?}"),
        }
    }

    #[test]
    fn ask_to_follow_adds_the_follow_gate_after_the_welcome_tap() {
        use crate::{Node, flow::FollowStatus};
        let (template, answers) = link_answers("en");
        let toggles = Toggles::from([
            ("welcome_message".into(), true),
            ("ask_to_follow".into(), true),
        ]);
        let flow = render(&template, &toggles, &answers).unwrap();
        assert_eq!(flow.validate(crate::FlowOrigin::Comment), Ok(()));
        assert_eq!(flow.nodes.len(), 4);
        let welcome = &flow.nodes[&flow.start.unwrap()];
        let gate_id = postback_target(welcome).unwrap();
        let Node::Condition(gate) = &flow.nodes[&gate_id] else {
            panic!("the welcome tap goes to the condition")
        };
        let link = gate.rules[0].next.unwrap();
        assert!(matches!(
            gate.rules[0].when,
            crate::flow::Predicate::FollowStatus {
                operator: crate::flow::Operator::Is,
                value: FollowStatus::Yes
            }
        ));
        let limit = gate.visit_limit.as_ref().unwrap();
        assert_eq!((limit.max_visits, limit.next), (3, Some(link)));
        let request = &flow.nodes[&gate.otherwise.unwrap()];
        let Node::SendMessage(m) = request else {
            panic!("else is the request")
        };
        assert_eq!(
            m.text,
            "Almost there! Follow us, then tap the button below to get the link."
        );
        assert_eq!(m.buttons[0].title, "I’m following");
        assert_eq!(m.next, None);
        assert_eq!(postback_target(request), Some(gate_id));
        let Node::SendMessage(link) = &flow.nodes[&link] else {
            panic!("the link")
        };
        assert_eq!(link.text, "Here’s the link you asked for 👇");

        let (template, answers) = link_answers("pt-BR");
        let flow = render(&template, &toggles, &answers).unwrap();
        let Node::SendMessage(m) = &flow.nodes[&gate.otherwise.unwrap()] else {
            panic!("the request")
        };
        assert_eq!(m.buttons[0].title, "Já estou seguindo");
    }

    #[test]
    fn without_ask_to_follow_the_welcome_tap_goes_straight_to_the_link() {
        let (template, answers) = link_answers("en");
        let toggles = Toggles::from([("welcome_message".into(), true)]);
        let flow = render(&template, &toggles, &answers).unwrap();
        assert_eq!(flow.nodes.len(), 2);
        assert!(
            !flow
                .nodes
                .values()
                .any(|n| matches!(n, crate::Node::Condition(_)))
        );
        let link = postback_target(&flow.nodes[&flow.start.unwrap()]).unwrap();
        let crate::Node::SendMessage(link) = &flow.nodes[&link] else {
            panic!("the link")
        };
        assert_eq!(link.text, "Here’s the link you asked for 👇");
        // The request's answers are not validated while the toggle is off.
        let mut answers = answers;
        answers.insert("follow_button_title".into(), serde_json::json!(""));
        assert!(render(&template, &toggles, &answers).is_ok());
    }

    #[test]
    fn ask_to_follow_requires_the_welcome_message_and_valid_texts() {
        let (template, mut answers) = link_answers("en");
        let errors = render(
            &template,
            &Toggles::from([("ask_to_follow".into(), true)]),
            &answers,
        )
        .unwrap_err();
        assert_eq!(
            errors.iter().map(|e| e.field.as_str()).collect::<Vec<_>>(),
            ["ask_to_follow"]
        );
        answers.insert("follow_text".into(), serde_json::json!(""));
        answers.insert(
            "follow_button_title".into(),
            serde_json::json!("x".repeat(21)),
        );
        let toggles = Toggles::from([
            ("welcome_message".into(), true),
            ("ask_to_follow".into(), true),
        ]);
        let errors = render(&template, &toggles, &answers).unwrap_err();
        assert_eq!(
            errors.iter().map(|e| e.field.as_str()).collect::<Vec<_>>(),
            ["follow_text", "follow_button_title"]
        );
    }
}
