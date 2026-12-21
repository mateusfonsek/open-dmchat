//! Comment → private reply with the link: the comment-to-dm-link Quick
//! Automation with only the link message, from the form to Meta.

use chrono::Duration;
use dmchat_channel_instagram::graph::{GraphMethod, GraphRequest};
use dmchat_test_support::{
    TestApp,
    fixtures::{self, Comment},
    graph_error,
};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

const IG: &str = "17840000000000001";
const OTHER_IG: &str = "17840000000000002";
const POST: &str = "8000000000000001";
const OTHER_POST: &str = "8000000000000002";

struct Owner {
    cookie: String,
    account: Uuid,
}

impl Owner {
    fn uri(&self, path: &str) -> String {
        format!("/api/accounts/{}{path}", self.account)
    }
}

async fn owner(app: &TestApp, business: &str, ig: &str) -> Owner {
    let (cookie, account) = app.sign_in_account(business, ig).await;
    Owner { cookie, account }
}

fn link_answers(scope: Value) -> Value {
    let mut answers = json!({
        "post_scope": "specific",
        "media_id": POST,
        "keywords": ["link"],
        "exclude_keywords": [],
        "include_replies": false,
        "link_text": "Here is the guide 👇",
        "link_buttons": [
            {"title": "Read the guide", "url": "https://example.com/guide"},
            {"title": "Shop", "url": "https://example.com/shop"}
        ]
    });
    for (key, value) in scope.as_object().unwrap() {
        answers[key] = value.clone();
    }
    answers
}

async fn create(app: &TestApp, owner: &Owner) -> Value {
    let created = app
        .send_json(
            "POST",
            &owner.uri("/automations"),
            &owner.cookie,
            &json!({"template_id": "comment-to-dm-link", "language": "en"}),
        )
        .await;
    assert_eq!(created.status, 201, "{}", created.text());
    created.json()
}

async fn save(
    app: &TestApp,
    owner: &Owner,
    id: &str,
    answers: &Value,
) -> dmchat_test_support::TestResponse {
    app.send_json(
        "PUT",
        &owner.uri(&format!("/automations/{id}")),
        &owner.cookie,
        &json!({"toggles": {}, "answers": answers}),
    )
    .await
}

async fn activate(app: &TestApp, owner: &Owner, id: &str) -> dmchat_test_support::TestResponse {
    app.with_cookie(
        "POST",
        &owner.uri(&format!("/automations/{id}/activate")),
        &owner.cookie,
    )
    .await
}

/// Creates, saves and activates a link automation; returns its id.
async fn live_automation(app: &TestApp, owner: &Owner, scope: Value) -> String {
    let id = create(app, owner).await["id"].as_str().unwrap().to_owned();
    let saved = save(app, owner, &id, &link_answers(scope)).await;
    assert_eq!(saved.status, 200, "{}", saved.text());
    let active = activate(app, owner, &id).await;
    assert_eq!(active.status, 200, "{}", active.text());
    assert_eq!(active.json()["status"], "active");
    id
}

async fn comment(app: &TestApp, ig: &str, comment: Comment) {
    assert_eq!(app.post_webhook(&comment.delivery(ig)).await.status, 200);
    app.drain_jobs().await;
}

fn sends(app: &TestApp, ig: &str) -> Vec<GraphRequest> {
    app.graph
        .calls_to(GraphMethod::Post, &format!("/{ig}/messages"))
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_matching_root_comment_gets_one_private_reply_with_the_link(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    live_automation(&app, &owner, json!({})).await;
    app.graph.respond(
        GraphMethod::Post,
        &format!("/{IG}/messages"),
        json!({"recipient_id": fixtures::CONTACT_ID, "message_id": "mid.1"}),
    );

    comment(
        &app,
        IG,
        Comment::new("18000000000000001", "Send me the LÍNK please!"),
    )
    .await;

    let sent = sends(&app, IG);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].access_token, "synthetic-grant");
    assert_eq!(
        sent[0].body,
        Some(json!({
            "recipient": {"comment_id": "18000000000000001"},
            "message": {"attachment": {"type": "template", "payload": {
                "template_type": "button",
                "text": "Here is the guide 👇",
                "buttons": [
                    {"type": "web_url", "url": "https://example.com/guide", "title": "Read the guide"},
                    {"type": "web_url", "url": "https://example.com/shop", "title": "Shop"}
                ]
            }}}
        }))
    );
    // Nothing else is sent later.
    app.advance(Duration::hours(1));
    app.drain_jobs().await;
    assert_eq!(sends(&app, IG).len(), 1);
    // The run and its message are recorded (Activity reads these).
    let mut tx = dmchat_db::account::begin(&app.pool, owner.account)
        .await
        .unwrap();
    let (status, steps): (String, i64) = sqlx::query_as(
        "SELECT r.status, (SELECT count(*) FROM step_execution s WHERE s.run_id = r.id) FROM run r",
    )
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    assert_eq!((status.as_str(), steps), ("completed", 1));
    let (kind, delivered, message_id): (String, String, Option<String>) =
        sqlx::query_as("SELECT kind, status, platform_message_id FROM outbound_message")
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    assert_eq!(
        (kind.as_str(), delivered.as_str(), message_id.as_deref()),
        ("private_reply", "sent", Some("mid.1"))
    );
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn non_matching_comments_other_posts_replies_and_own_comments_start_nothing(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    live_automation(&app, &owner, json!({})).await;

    for c in [
        Comment::new("18000000000000001", "I use linkedin"),
        Comment::new("18000000000000002", "nice post"),
        Comment::new("18000000000000003", "link").on(OTHER_POST),
        Comment::new("18000000000000004", "link").by(IG),
        Comment::new("18000000000000005", "link").reply_to("18000000000000009"),
    ] {
        comment(&app, IG, c).await;
    }

    assert!(sends(&app, IG).is_empty(), "{:?}", app.graph.calls());
    // The account's own comment did not even create a contact.
    let mut tx = dmchat_db::account::begin(&app.pool, owner.account)
        .await
        .unwrap();
    let identities: Vec<String> = sqlx::query_scalar("SELECT external_id FROM contact_identity")
        .fetch_all(&mut *tx)
        .await
        .unwrap();
    assert_eq!(identities, [fixtures::CONTACT_ID]);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn any_post_scope_matches_comments_on_every_post(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    live_automation(&app, &owner, json!({"post_scope": "any", "media_id": null})).await;

    comment(&app, IG, Comment::new("18000000000000001", "link").on(POST)).await;
    comment(
        &app,
        IG,
        Comment::new("18000000000000002", "LINK!")
            .on(OTHER_POST)
            .by("9000000000000002"),
    )
    .await;

    let recipients: Vec<Value> = sends(&app, IG)
        .into_iter()
        .map(|r| r.body.unwrap()["recipient"].clone())
        .collect();
    assert_eq!(
        recipients,
        [
            json!({"comment_id": "18000000000000001"}),
            json!({"comment_id": "18000000000000002"})
        ]
    );
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_duplicated_webhook_delivery_does_not_send_twice(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    live_automation(&app, &owner, json!({})).await;
    let c = Comment::new("18000000000000001", "link");

    // Twice before processing, once in a batch with itself, once after.
    app.post_webhook(&c.delivery(IG)).await;
    app.post_webhook(&c.delivery(IG)).await;
    app.post_webhook(&fixtures::delivery(vec![c.entry(IG), c.entry(IG)]))
        .await;
    app.drain_jobs().await;
    comment(&app, IG, c).await;

    assert_eq!(sends(&app, IG).len(), 1);
    let mut tx = dmchat_db::account::begin(&app.pool, owner.account)
        .await
        .unwrap();
    let runs: i64 = sqlx::query_scalar("SELECT count(*) FROM run")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(runs, 1);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_new_comment_from_the_same_contact_gets_its_own_private_reply(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    live_automation(&app, &owner, json!({})).await;

    comment(&app, IG, Comment::new("18000000000000001", "link")).await;
    comment(&app, IG, Comment::new("18000000000000002", "link again")).await;

    assert_eq!(sends(&app, IG).len(), 2);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn the_form_starts_with_localised_defaults_and_rejects_what_instagram_cannot_send(
    pool: PgPool,
) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    let created = app
        .send_json(
            "POST",
            &owner.uri("/automations"),
            &owner.cookie,
            &json!({"template_id": "comment-to-dm-link", "language": "pt-BR"}),
        )
        .await
        .json();
    assert_eq!(created["status"], "draft");
    assert_eq!(created["draft_saved"], false);
    assert_eq!(
        created["answers"]["link_text"],
        "Aqui está o link que você pediu 👇"
    );
    assert_eq!(
        created["answers"]["link_buttons"],
        json!([{"title": "Abrir link", "url": ""}])
    );
    assert!(
        created["toggles"]
            .as_object()
            .unwrap()
            .values()
            .all(|on| on == false)
    );
    let id = created["id"].as_str().unwrap();

    // Activating an unsaved form is refused.
    assert_eq!(activate(&app, &owner, id).await.status, 422);

    let mut answers = link_answers(json!({}));
    answers["media_id"] = Value::Null;
    answers["keywords"] = json!([]);
    answers["link_text"] = json!("a".repeat(641));
    answers["link_buttons"] = json!([
        {"title": "x".repeat(21), "url": "https://example.com"},
        {"title": "ok", "url": "http://example.com"},
        {"title": "ok", "url": "https://example.com"},
        {"title": "ok", "url": "https://example.com"}
    ]);
    let rejected = save(&app, &owner, id, &answers).await;
    assert_eq!(rejected.status, 422);
    let errors = rejected.json()["errors"].clone();
    let codes: Vec<(String, String)> = errors
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            let at = match (&e["index"], &e["part"]) {
                (Value::Number(i), Value::String(p)) => format!("[{i}].{p}"),
                _ => String::new(),
            };
            (
                format!("{}{at}", e["field"].as_str().unwrap()),
                e["code"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    for expected in [
        ("media_id", "required"),
        ("keywords", "required"),
        ("link_text", "too_long"),
        ("link_buttons", "too_many"),
        ("link_buttons[0].title", "too_long"),
        ("link_buttons[1].url", "invalid_url"),
    ] {
        assert!(
            codes.contains(&(expected.0.into(), expected.1.into())),
            "{expected:?} missing in {codes:?}"
        );
    }
    let too_long = errors
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["field"] == "link_text")
        .unwrap();
    assert_eq!(
        (too_long["limit"].clone(), too_long["unit"].clone()),
        (json!(640), json!("chars"))
    );

    // Nothing was saved and nothing is live.
    let detail = app
        .with_cookie(
            "GET",
            &owner.uri(&format!("/automations/{id}")),
            &owner.cookie,
        )
        .await
        .json();
    assert_eq!(detail["draft_saved"], false);
    comment(&app, IG, Comment::new("18000000000000001", "link")).await;
    assert!(sends(&app, IG).is_empty());

    // Turning on a toggle whose requirement is off is rejected.
    let toggled = app
        .send_json(
            "PUT",
            &owner.uri(&format!("/automations/{id}")),
            &owner.cookie,
            &json!({"toggles": {"ask_to_follow": true}, "answers": link_answers(json!({}))}),
        )
        .await;
    assert_eq!(toggled.status, 422);
    assert_eq!(toggled.json()["errors"][0]["code"], "requires");
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn saving_keeps_a_draft_and_only_activate_makes_it_live(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    let id = create(&app, &owner).await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let saved = save(&app, &owner, &id, &link_answers(json!({})))
        .await
        .json();
    assert_eq!(saved["status"], "draft");
    assert_eq!(saved["draft_saved"], true);
    assert_eq!(saved["live_version"], Value::Null);

    comment(&app, IG, Comment::new("18000000000000001", "link")).await;
    assert!(sends(&app, IG).is_empty());

    let active = activate(&app, &owner, &id).await.json();
    assert_eq!(active["live_version"], 1);
    assert_eq!(active["has_unpublished_changes"], false);
    comment(&app, IG, Comment::new("18000000000000002", "link")).await;
    assert_eq!(sends(&app, IG).len(), 1);

    // Saving again changes the draft only: the live keyword stays "link".
    let edited = save(
        &app,
        &owner,
        &id,
        &link_answers(json!({"keywords": ["guide"]})),
    )
    .await
    .json();
    assert_eq!(edited["has_unpublished_changes"], true);
    assert_eq!(edited["live_version"], 1);
    comment(&app, IG, Comment::new("18000000000000003", "guide")).await;
    comment(&app, IG, Comment::new("18000000000000004", "link")).await;
    let recipients: Vec<Value> = sends(&app, IG)
        .into_iter()
        .map(|r| r.body.unwrap()["recipient"]["comment_id"].clone())
        .collect();
    assert_eq!(
        recipients,
        [json!("18000000000000002"), json!("18000000000000004")]
    );

    let listed = app
        .with_cookie("GET", &owner.uri("/automations"), &owner.cookie)
        .await
        .json();
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["id"], id.as_str());
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn lists_recent_posts_for_the_picker(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    app.graph.respond(
        GraphMethod::Get,
        &format!("/{IG}/media"),
        json!({"data": [
            {"id": POST, "caption": "New guide", "media_type": "IMAGE", "media_product_type": "FEED",
             "media_url": "https://example.com/1.jpg", "permalink": "https://example.com/p/1",
             "timestamp": "2029-12-31T10:00:00+0000"},
            {"id": OTHER_POST, "media_type": "VIDEO", "media_product_type": "REELS",
             "thumbnail_url": "https://example.com/2.jpg"}
        ]}),
    );

    let posts = app
        .with_cookie("GET", &owner.uri("/media"), &owner.cookie)
        .await;
    assert_eq!(posts.status, 200);
    let posts = posts.json();
    assert_eq!(posts[0]["caption"], "New guide");
    assert_eq!(posts[1]["thumbnail_url"], "https://example.com/2.jpg");
    assert_eq!(posts[1]["caption"], Value::Null);
    let call = &app
        .graph
        .calls_to(GraphMethod::Get, &format!("/{IG}/media"))[0];
    assert_eq!(call.access_token, "synthetic-grant");
    assert!(
        call.query.contains(&(
            "fields".into(),
            "id,caption,media_type,media_product_type,thumbnail_url,media_url,permalink,timestamp"
                .into()
        ))
    );
    assert!(!posts.to_string().contains("synthetic-grant"));

    app.graph.fail(
        GraphMethod::Get,
        &format!("/{IG}/media"),
        graph_error(2, None),
    );
    assert_eq!(
        app.with_cookie("GET", &owner.uri("/media"), &owner.cookie)
            .await
            .status,
        502
    );
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_used_private_reply_is_recorded_and_temporary_errors_are_retried(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    live_automation(&app, &owner, json!({})).await;
    let path = format!("/{IG}/messages");
    app.graph
        .fail(GraphMethod::Post, &path, graph_error(-1, Some(2_534_023)))
        .fail(GraphMethod::Post, &path, graph_error(4, None))
        .respond(GraphMethod::Post, &path, json!({"message_id": "mid.2"}));

    comment(&app, IG, Comment::new("18000000000000001", "link")).await;
    comment(&app, IG, Comment::new("18000000000000002", "link")).await;
    assert_eq!(sends(&app, IG).len(), 2);
    app.advance(Duration::minutes(1));
    app.drain_jobs().await;
    assert_eq!(sends(&app, IG).len(), 3);

    let mut tx = dmchat_db::account::begin(&app.pool, owner.account)
        .await
        .unwrap();
    let rows: Vec<(String, String, Option<String>)> = sqlx::query_as(
        "SELECT comment_id, status, error_reason FROM outbound_message ORDER BY comment_id",
    )
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    assert_eq!(
        rows,
        [
            (
                "18000000000000001".into(),
                "failed".into(),
                Some("private reply already used".into())
            ),
            ("18000000000000002".into(), "sent".into(), None),
        ]
    );
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn account_a_cannot_read_or_affect_account_b(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let a = owner(&app, "business-a", IG).await;
    let b = owner(&app, "business-b", OTHER_IG).await;
    let b_automation =
        live_automation(&app, &b, json!({"post_scope": "any", "media_id": null})).await;

    // A's session reaching for B's Account or automation: 404 everywhere.
    let foreign = |path: &str| format!("/api/accounts/{}{path}", b.account);
    let automation = format!("/automations/{b_automation}");
    for (method, uri) in [
        ("GET", foreign("/automations")),
        ("GET", foreign("/media")),
        ("GET", foreign(&automation)),
        ("POST", foreign(&format!("{automation}/activate"))),
    ] {
        assert_eq!(
            app.with_cookie(method, &uri, &a.cookie).await.status,
            404,
            "{method} {uri}"
        );
    }
    for (method, uri) in [
        ("PUT", foreign(&automation)),
        ("POST", foreign("/automations")),
    ] {
        let body = json!({"toggles": {}, "answers": link_answers(json!({})),
                          "template_id": "comment-to-dm-link", "language": "en"});
        assert_eq!(
            app.send_json(method, &uri, &a.cookie, &body).await.status,
            404,
            "{method} {uri}"
        );
    }
    // B's automation id under A's own Account is not found either.
    assert_eq!(
        app.with_cookie("GET", &a.uri(&automation), &a.cookie)
            .await
            .status,
        404
    );
    assert_eq!(
        save(&app, &a, &b_automation, &link_answers(json!({})))
            .await
            .status,
        404
    );
    assert_eq!(activate(&app, &a, &b_automation).await.status, 404);
    // Without a session: 401.
    assert_eq!(app.get(&a.uri("/automations")).await.status, 401);

    // A sees none of B's automations, and B's are unchanged.
    let listed = app
        .with_cookie("GET", &a.uri("/automations"), &a.cookie)
        .await
        .json();
    assert_eq!(listed, json!([]));
    let b_detail = app
        .with_cookie("GET", &b.uri(&automation), &b.cookie)
        .await
        .json();
    assert_eq!(b_detail["answers"]["keywords"], json!(["link"]));

    // A comment on A's Instagram account never runs B's automation.
    comment(&app, IG, Comment::new("18000000000000001", "link")).await;
    assert!(sends(&app, IG).is_empty());
    assert!(sends(&app, OTHER_IG).is_empty());
    comment(&app, OTHER_IG, Comment::new("18000000000000002", "link")).await;
    assert_eq!(sends(&app, OTHER_IG).len(), 1);
}
