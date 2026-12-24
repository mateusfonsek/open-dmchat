//! The same form fixture is submitted by the web tests and through the API here.
use chrono::Duration;
use dmchat_channel_instagram::graph::{
    GraphMethod::{Get, Post},
    GraphRequest,
};
use dmchat_test_support::{
    TestApp,
    fixtures::{self, Comment},
    graph_error,
};
use serde_json::{Value, json};
use sqlx::PgPool;

const IG: &str = "17840000000000001";

fn form(mask: u8) -> Value {
    let answers: Value = serde_json::from_str(include_str!("fixtures/link-answers.json")).unwrap();
    json!({"answers":answers,"toggles":{
        "like_comment":mask&1!=0,"public_reply":mask&2!=0,
        "welcome_message":mask&4!=0,"ask_to_follow":mask&8!=0
    }})
}

struct Draft<'a> {
    app: &'a TestApp,
    cookie: String,
    uri: String,
}

impl<'a> Draft<'a> {
    async fn new(app: &'a TestApp) -> Self {
        let (cookie, account) = app.sign_in_account("portfolio", IG).await;
        let base = format!("/api/accounts/{account}/automations");
        let res = app
            .send_json(
                "POST",
                &base,
                &cookie,
                &json!({"template_id":"comment-to-dm-link","language":"en"}),
            )
            .await;
        assert_eq!(res.status, 201);
        let uri = format!("{base}/{}", res.json()["id"].as_str().unwrap());
        Self { app, cookie, uri }
    }

    async fn reject(&self, body: &Value, field: &str, code: &str) -> Value {
        let res = self
            .app
            .send_json("PUT", &self.uri, &self.cookie, body)
            .await;
        assert_eq!(res.status, 422, "{field} {code}");
        let data = res.json();
        let errors = data["errors"].as_array().unwrap();
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert_eq!(errors[0]["field"], field);
        assert_eq!(errors[0]["code"], code, "{field}");
        errors[0].clone()
    }

    async fn assert_unsaved(&self) {
        let res = self
            .app
            .send_json(
                "POST",
                &format!("{}/activate", self.uri),
                &self.cookie,
                &json!({"revision":0}),
            )
            .await;
        assert_eq!(res.status, 422);
        let detail = self
            .app
            .with_cookie("GET", &self.uri, &self.cookie)
            .await
            .json();
        assert_eq!(detail["revision"], 0);
        assert_eq!(detail["draft_saved"], false);
        assert_eq!(detail["status"], "draft");
    }
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn create_refuses_nul_before_storing_anything(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let (cookie, account) = app.sign_in_account("portfolio", IG).await;
    let uri = format!("/api/accounts/{account}/automations");
    let valid = json!({"template_id":"comment-to-dm-link","language":"en"});
    for (key, value) in [
        ("template_id", json!("bad\0id")),
        ("language", json!("en\0")),
        ("extra", json!([{"nested":"bad\0"}])),
        ("bad\0key", json!(true)),
    ] {
        let mut body = valid.clone();
        body[key] = value;
        assert_eq!(
            app.send_json("POST", &uri, &cookie, &body).await.status,
            422,
            "{key}"
        );
    }
    for malformed in [
        json!([]),
        json!({"language":"en"}),
        json!({"template_id":1,"language":"en"}),
    ] {
        let res = app.send_json("POST", &uri, &cookie, &malformed).await;
        assert_eq!(res.status, 422, "{malformed}");
    }
    assert_eq!(
        app.with_cookie("GET", &uri, &cookie).await.json(),
        json!([])
    );
    // Other unknown fields are still ignored.
    let mut body = valid;
    body["extra"] = json!(true);
    let res = app.send_json("POST", &uri, &cookie, &body).await;
    assert_eq!(res.status, 201);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn malformed_forms_return_one_error_per_field_and_never_save(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let draft = Draft::new(&app).await;
    for (group, code) in [("answers", "unknown_answer"), ("toggles", "unknown_toggle")] {
        let mut body = form(15);
        body[group]["typo"] = json!(false);
        draft.reject(&body, "typo", code).await;
        for field in form(15)[group].as_object().unwrap().keys() {
            let mut body = form(15);
            body[group][field] = json!(42);
            draft.reject(&body, field, "invalid").await;
        }
    }
    for (field, value) in [
        ("keywords", json!(["li\0nk"])),
        ("public_reply_variants", json!(["hi", "ok\0"])),
        (
            "link_buttons",
            json!([{"title":"a\0","url":"https://example.com"}]),
        ),
        (
            "link_buttons",
            json!([{"title":"a","url":"https://example.com/\0"}]),
        ),
        ("keywords", json!("link")),
        ("exclude_keywords", json!([true])),
        ("include_replies", json!("false")),
        ("public_reply_variants", json!([null])),
        (
            "link_buttons",
            json!([{"title":3,"url":"https://example.com"}]),
        ),
    ] {
        let mut body = form(15);
        body["answers"][field] = value;
        draft.reject(&body, field, "invalid").await;
    }
    for (positive, excluded) in [
        ("link", "LÍNK!"),
        ("send link", "Send,\nlink"),
        ("❤️", "❤"),
        ("quero link", "link"),
        ("eu QUÉRO,\nlink agora", "quero link"),
        ("❤️🔥", "🔥"),
        ("link‼️", "‼"),
    ] {
        let mut body = form(15);
        body["answers"]["keywords"] = json!([positive, "guide"]);
        body["answers"]["exclude_keywords"] = json!(["no", excluded]);
        assert_eq!(
            draft
                .reject(&body, "exclude_keywords", "keyword_conflict")
                .await["index"],
            1
        );
    }
    draft.assert_unsaved().await;
}

impl Draft<'_> {
    async fn publish(&self, body: &Value) {
        let saved = self
            .app
            .send_json("PUT", &self.uri, &self.cookie, body)
            .await;
        assert_eq!(saved.status, 200, "{}", saved.text());
        let active = self
            .app
            .send_json(
                "POST",
                &format!("{}/activate", self.uri),
                &self.cookie,
                &json!({"revision":saved.json()["revision"]}),
            )
            .await;
        assert_eq!(active.status, 200, "{}", active.text());
        assert_eq!(active.json()["status"], "active");
        assert_eq!(active.json()["answers"], body["answers"]);
        assert_eq!(active.json()["toggles"], body["toggles"]);
    }
}

fn post(path: String, body: Value) -> GraphRequest {
    GraphRequest::new(Post, path, "synthetic-grant").json(body)
}

fn message(recipient: Value, text: &str, button: Value) -> GraphRequest {
    post(
        format!("/{IG}/messages"),
        json!({
            "recipient":recipient,"message":{"attachment":{"type":"template","payload":{
                "template_type":"button","text":text,"buttons":[button]
            }}}
        }),
    )
}

async fn deliver(app: &TestApp, event: Value) {
    app.advance(Duration::seconds(5));
    assert_eq!(app.post_webhook(&event).await.status, 200);
    for _ in 0..3 {
        app.drain_jobs().await;
        app.advance(Duration::seconds(5));
    }
}

async fn journey(app: &TestApp, mask: u8, scenario: usize, statuses: &[Option<bool>]) {
    let contact = format!("9{mask:02}{scenario}");
    let comment = format!("comment-{contact}");
    let before = app.graph.calls().len();
    let mut expected = Vec::new();
    let mut recipient = json!({"comment_id":comment});
    if mask & 1 != 0 {
        expected.push(post(format!("/{IG}/likes"), recipient.clone()));
    }
    if mask & 2 != 0 {
        expected.push(post(
            format!("/{comment}/replies"),
            json!({"message":"Sent!"}),
        ));
    }
    deliver(
        app,
        Comment::new(&comment, "LÍNK!").by(&contact).delivery(IG),
    )
    .await;
    if mask & 4 != 0 {
        let checks = if mask & 8 != 0 { statuses } else { &[] };
        // After three unsuccessful checks one final tap bypasses the gate.
        for visit in 0..=checks.len() {
            let (text, title) = if visit == 0 {
                ("Hi!", "Send it")
            } else {
                ("Follow us", "Done")
            };
            let calls = app.graph.calls();
            let payload = calls
                .last()
                .unwrap()
                .body
                .as_ref()
                .unwrap()
                .pointer("/message/attachment/payload/buttons/0/payload")
                .and_then(Value::as_str)
                .expect("a signed postback");
            expected.push(message(
                recipient,
                text,
                json!({"type":"postback","title":title,"payload":payload}),
            ));
            assert_eq!(
                &calls[before..],
                expected,
                "mask {mask}, scenario {scenario}"
            );
            recipient = json!({"id":contact});
            let status = checks.get(visit);
            if let Some(follows) = status {
                let path = format!("/{contact}");
                match follows {
                    Some(yes) => app.graph.respond(
                        Get,
                        &path,
                        json!({"is_user_follow_business":yes,"id":contact}),
                    ),
                    None => app.graph.fail(Get, &path, graph_error(230, None)),
                };
                expected.push(
                    GraphRequest::new(Get, path, "synthetic-grant")
                        .query("fields", "is_user_follow_business"),
                );
            }
            let tap = json!({
                "sender":{"id":contact},"recipient":{"id":IG},
                "postback":{"mid":format!("tap-{contact}-{visit}"),"title":title,"payload":payload}
            });
            let event = fixtures::delivery(vec![json!({"id": IG, "messaging": [tap]})]);
            deliver(app, event).await;
            if status == Some(&Some(true)) {
                break;
            }
        }
    }
    expected.push(message(
        recipient,
        "Here it is",
        json!({"type":"web_url","title":"Open","url":"https://example.com/guide"}),
    ));
    assert_eq!(
        &app.graph.calls()[before..],
        expected,
        "mask {mask}, scenario {scenario}"
    );
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn every_toggle_combination_and_follow_journey(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let draft = Draft::new(&app).await;
    let scenarios: &[&[Option<bool>]] = &[
        &[Some(true)],
        &[Some(false), Some(true)],
        &[Some(false); 3],
        &[None; 3],
    ];
    for mask in 0..16 {
        let body = form(mask);
        if mask & 8 != 0 && mask & 4 == 0 {
            let detail = || app.with_cookie("GET", &draft.uri, &draft.cookie);
            let before = detail().await.json();
            draft.reject(&body, "ask_to_follow", "requires").await;
            assert_eq!(detail().await.json(), before);
            continue;
        }
        draft.publish(&body).await;
        for (index, statuses) in scenarios.iter().enumerate() {
            journey(&app, mask, index, statuses).await;
        }
    }
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn answer_boundaries_on_save_and_activation(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let draft = Draft::new(&app).await;
    let mut maximum = form(15);
    for (field, pointer, max) in [
        ("welcome_text", "/answers/welcome_text", 640),
        ("welcome_button_title", "/answers/welcome_button_title", 20),
        ("follow_text", "/answers/follow_text", 640),
        ("follow_button_title", "/answers/follow_button_title", 20),
        ("link_text", "/answers/link_text", 640),
        ("link_buttons", "/answers/link_buttons/0/title", 20),
        (
            "public_reply_variants",
            "/answers/public_reply_variants/0",
            2200,
        ),
    ] {
        let limit = "📩".repeat(max);
        *maximum.pointer_mut(pointer).unwrap() = json!(limit);
        for (text, code) in [
            (String::new(), "required"),
            (" \n\t".into(), "required"),
            (format!("{limit}é"), "too_long"),
        ] {
            let mut body = form(15);
            *body.pointer_mut(pointer).unwrap() = json!(text);
            let error = draft.reject(&body, field, code).await;
            if code == "too_long" {
                assert_eq!(error["limit"], max);
                assert_eq!(error["unit"], "chars");
            }
            if field == "link_buttons" || field == "public_reply_variants" {
                assert_eq!(error["index"], 0);
            }
            if field == "link_buttons" {
                assert_eq!(error["part"], "title");
            }
        }
    }
    for field in ["public_reply_variants", "link_buttons"] {
        let item = maximum["answers"][field][0].clone();
        maximum["answers"][field] = json!(vec![item.clone(); 3]);
        for (count, code, limit) in [(0, "too_few", 1), (4, "too_many", 3)] {
            let mut body = form(15);
            body["answers"][field] = json!(vec![item.clone(); count]);
            assert_eq!(draft.reject(&body, field, code).await["limit"], limit);
        }
    }
    for (field, value, code) in [
        ("post_scope", json!(""), "invalid"),
        ("post_scope", json!(" "), "invalid"),
        ("post_scope", json!("next"), "invalid"),
        ("media_id", Value::Null, "required"),
        ("media_id", json!(""), "required"),
        ("media_id", json!("  "), "required"),
        ("keywords", json!([]), "required"),
        ("keywords", json!([""]), "invalid"),
        ("keywords", json!(["link", "  "]), "invalid"),
        ("exclude_keywords", json!([""]), "invalid"),
        ("exclude_keywords", json!([" "]), "invalid"),
        ("link_text", json!("link\u{0}"), "invalid"),
    ] {
        let mut body = form(15);
        body["answers"][field] = value;
        draft.reject(&body, field, code).await;
    }
    let mut missing = form(15);
    missing["answers"]
        .as_object_mut()
        .unwrap()
        .remove("media_id");
    draft.reject(&missing, "media_id", "required").await;
    for url in [
        "",
        "  ",
        "http://example.com",
        "javascript:alert(1)",
        "https://",
        "https://bad host",
        "https://example.com/a\\b",
        "https://example.com/a\u{1}b",
        "https:example.com",
        "https:///example.com",
        "https://example.com/a b",
        "https://exa\nmple.com",
    ] {
        let mut body = form(15);
        body["answers"]["link_buttons"][0]["url"] = json!(url);
        let code = if url.trim().is_empty() {
            "required"
        } else {
            "invalid_url"
        };
        let error = draft.reject(&body, "link_buttons", code).await;
        assert_eq!(error["index"], 0);
        assert_eq!(error["part"], "url");
    }
    draft.assert_unsaved().await;
    maximum["answers"]["link_buttons"][0]["url"] = json!("https://café.example.com/guia");
    maximum["answers"]["link_buttons"][1]["url"] =
        json!(format!("https://example.com/{}", "a".repeat(8192)));
    maximum["answers"]["keywords"] = json!(vec!["link"; 4096]);
    maximum["answers"]["exclude_keywords"] = json!(vec!["stop"; 4096]);
    draft.publish(&maximum).await;
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn emoji_keywords_trigger_and_exclude_through_the_worker(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let draft = Draft::new(&app).await;
    for (i, emoji) in ["‼️", "⁉️", "〰️", "〽️", "#️⃣", "*️⃣", "1️⃣"]
        .iter()
        .enumerate()
    {
        let mut body = form(0);
        body["answers"]["keywords"] = json!([emoji]);
        body["answers"]["exclude_keywords"] = json!(["🔥"]);
        draft.publish(&body).await;
        let before = app.graph.calls().len();
        let id = format!("emoji-{i}");
        deliver(&app, fixtures::comment(IG, &id, emoji)).await;
        assert_eq!(app.graph.calls().len(), before + 1, "{emoji}");
        body["answers"]["keywords"] = json!(["link"]);
        body["answers"]["exclude_keywords"] = json!([emoji]);
        draft.publish(&body).await;
        deliver(
            &app,
            fixtures::comment(IG, &format!("skip-{i}"), &format!("link {emoji}")),
        )
        .await;
        assert_eq!(app.graph.calls().len(), before + 1, "{emoji}");
    }
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn optional_null_answers_behave_like_omitted_answers(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let draft = Draft::new(&app).await;
    let mut body = form(0);
    for field in [
        "exclude_keywords",
        "include_replies",
        "welcome_text",
        "welcome_button_title",
        "follow_text",
        "follow_button_title",
        "public_reply_variants",
    ] {
        body["answers"][field] = Value::Null;
    }
    draft.publish(&body).await;
    let before = app.graph.calls().len();
    deliver(
        &app,
        Comment::new("reply", "link").reply_to("root").delivery(IG),
    )
    .await;
    assert_eq!(app.graph.calls().len(), before);
    deliver(&app, fixtures::comment(IG, "root", "no link")).await;
    assert_eq!(app.graph.calls().len(), before + 1);
    body["answers"]["link_text"] = Value::Null;
    draft.reject(&body, "link_text", "invalid").await;
}
