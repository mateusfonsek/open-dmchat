//! Comment → private reply with the link: the comment-to-dm-link Quick
//! Automation from the form to Meta.

use chrono::Duration;
use dmchat_channel_instagram::graph::{GraphMethod, GraphRequest};
use dmchat_test_support::{
    TestApp,
    fixtures::{self, Comment},
    graph_error, throttled,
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

async fn activate(
    app: &TestApp,
    owner: &Owner,
    id: &str,
    revision: i64,
) -> dmchat_test_support::TestResponse {
    app.send_json(
        "POST",
        &owner.uri(&format!("/automations/{id}/activate")),
        &owner.cookie,
        &json!({ "revision": revision }),
    )
    .await
}

/// Creates, saves and activates a link automation; returns its id.
async fn live_automation(app: &TestApp, owner: &Owner, scope: Value) -> String {
    let id = create(app, owner).await["id"].as_str().unwrap().to_owned();
    let saved = save(app, owner, &id, &link_answers(scope)).await;
    assert_eq!(saved.status, 200, "{}", saved.text());
    let revision = saved.json()["revision"].as_i64().unwrap();
    let active = activate(app, owner, &id, revision).await;
    assert_eq!(active.status, 200, "{}", active.text());
    assert_eq!(active.json()["status"], "active");
    id
}

async fn comment(app: &TestApp, ig: &str, comment: Comment) {
    assert_eq!(app.post_webhook(&comment.delivery(ig)).await.status, 200);
    app.drain_jobs().await;
}

/// Lets paced sends (one per interval per Instagram account) go out.
async fn deliver_paced(app: &TestApp) {
    for _ in 0..12 {
        app.advance(Duration::seconds(5));
        app.drain_jobs().await;
    }
}

fn sends(app: &TestApp, ig: &str) -> Vec<GraphRequest> {
    app.graph
        .calls_to(GraphMethod::Post, &format!("/{ig}/messages"))
}

async fn welcome(app: &TestApp, owner: &Owner) -> (String, String) {
    let draft = create(app, owner).await;
    let id = draft["id"].as_str().unwrap();
    assert_eq!(draft["answers"]["welcome_button_title"], "Send me the link");
    let saved = app
        .send_json(
            "PUT",
            &owner.uri(&format!("/automations/{id}")),
            &owner.cookie,
            &json!({
                "toggles": {"welcome_message": true},
                "answers": link_answers(json!({
                    "welcome_text": "Welcome!", "welcome_button_title": "Send it"
                }))
            }),
        )
        .await;
    assert_eq!(saved.status, 200, "{}", saved.text());
    let published = activate(app, owner, id, saved.json()["revision"].as_i64().unwrap()).await;
    assert_eq!(published.status, 200, "{}", published.text());
    comment(app, IG, Comment::new("welcome-comment", "link")).await;
    let sent = sends(app, IG);
    assert_eq!(sent.len(), 1);
    let body = sent[0].body.as_ref().unwrap();
    let token = body["message"]["attachment"]["payload"]["buttons"][0]["payload"]
        .as_str()
        .unwrap();
    assert!(token.len() < 1000);
    assert_eq!(
        *body,
        json!({
            "recipient": {"comment_id": "welcome-comment"},
            "message": {"attachment": {"type": "template", "payload": {
                "template_type": "button", "text": "Welcome!",
                "buttons": [{"type": "postback", "title": "Send it", "payload": token}]
            }}}
        })
    );
    (id.to_owned(), token.to_owned())
}

async fn tap(app: &TestApp, ig: &str, contact: &str, mid: &str, payload: &str, quick_reply: bool) {
    app.advance(Duration::seconds(5));
    let mut item = json!({"sender":{"id":contact},"recipient":{"id":ig}});
    if quick_reply {
        item["message"] = json!({"mid":mid,"text":"Send it","quick_reply":{"payload":payload}});
    } else {
        item["postback"] = json!({"mid":mid,"title":"Send it","payload":payload});
    }
    let delivery = fixtures::delivery(vec![json!({"id":ig,"messaging":[item]})]);
    assert_eq!(app.post_webhook(&delivery).await.status, 200);
    app.drain_jobs().await;
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn welcome_taps_keep_the_original_link_after_republish(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    let (id, token) = welcome(&app, &owner).await;
    tap(&app, IG, fixtures::CONTACT_ID, "first", &token, false).await;
    tap(&app, IG, fixtures::CONTACT_ID, "first", &token, false).await;
    assert_eq!(sends(&app, IG).len(), 2);
    let saved = save(
        &app,
        &owner,
        &id,
        &link_answers(json!({"link_buttons":[{"title":"New","url":"https://example.com/new"}]})),
    )
    .await
    .json();
    let published = activate(&app, &owner, &id, saved["revision"].as_i64().unwrap()).await;
    assert_eq!(published.json()["live_version"], 2);
    app.advance(Duration::days(2));
    tap(&app, IG, fixtures::CONTACT_ID, "second", &token, false).await;
    tap(&app, IG, fixtures::CONTACT_ID, "quick", &token, true).await;
    tap(&app, IG, fixtures::CONTACT_ID, "quick", &token, true).await;
    let sent = sends(&app, IG);
    assert_eq!(sent.len(), 4);
    for request in &sent[1..] {
        let body = request.body.as_ref().unwrap();
        assert_eq!(body["recipient"], json!({"id":fixtures::CONTACT_ID}));
        assert_eq!(
            body["message"]["attachment"]["payload"]["buttons"][0]["url"],
            "https://example.com/guide"
        );
    }
    let mut tx = dmchat_db::account::begin(&app.pool, owner.account)
        .await
        .unwrap();
    let counts: (i64, i64, i64) = sqlx::query_as(
        "SELECT count(*), count(DISTINCT flow_version_id), count(origin_comment_id)
           FROM run WHERE account_id = $1 AND status = 'completed'",
    )
    .bind(owner.account)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    assert_eq!(counts, (4, 1, 1));
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn welcome_rejects_tampering_wrong_contact_and_wrong_account(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let a = owner(&app, "portfolio", IG).await;
    let _b = owner(&app, "other", OTHER_IG).await;
    let (_, token) = welcome(&app, &a).await;
    let mut changed = token.clone();
    changed.replace_range(..1, if token.starts_with('0') { "1" } else { "0" });
    {
        #[derive(Clone, Default)]
        struct Logs(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);
        impl std::io::Write for Logs {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(buf);
                Ok(buf.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let logs = Logs::default();
        let writer = logs.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(move || writer.clone())
            .finish();
        let guard = tracing::subscriber::set_default(subscriber);
        tap(&app, IG, fixtures::CONTACT_ID, "bad", &changed, false).await;
        drop(guard);
        let output = logs.0.lock().unwrap();
        let text = String::from_utf8_lossy(&output);
        assert!(text.contains("ignoring invalid tap signature"));
        assert!(!text.contains(&changed));
    }
    tap(&app, IG, "another", "other-contact", &token, false).await;
    tap(
        &app,
        OTHER_IG,
        fixtures::CONTACT_ID,
        "wrong-account",
        &token,
        false,
    )
    .await;
    assert_eq!(sends(&app, IG).len(), 1);
    assert!(sends(&app, OTHER_IG).is_empty());
    let mut tx = dmchat_db::account::begin(&app.pool, a.account)
        .await
        .unwrap();
    let recorded: Vec<(String, Option<String>, Option<Uuid>)> = sqlx::query_as(
        "SELECT mid, hold_reason, run_id FROM message_event
          WHERE account_id=$1 AND status='recorded' ORDER BY mid",
    )
    .bind(a.account)
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    assert_eq!(
        recorded,
        [
            ("bad".into(), Some("invalid_payload".into()), None),
            (
                "other-contact".into(),
                Some("inactive_automation".into()),
                None
            ),
        ]
    );
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn welcome_tap_resumes_an_active_run_and_obeys_the_hourly_guard(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let a = owner(&app, "portfolio", IG).await;
    let (_, token) = welcome(&app, &a).await;
    let mut tx = dmchat_db::account::begin(&app.pool, a.account)
        .await
        .unwrap();
    sqlx::query("UPDATE account SET max_runs_per_contact_per_hour=1 WHERE id=$1")
        .bind(a.account)
        .execute(&mut *tx)
        .await
        .unwrap();
    // Model a run that moved on to a delay after sending its first message.
    sqlx::query("UPDATE run SET status='waiting_delay',ended_at=NULL WHERE account_id=$1")
        .bind(a.account)
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    tap(&app, IG, fixtures::CONTACT_ID, "resume", &token, false).await;
    assert_eq!(sends(&app, IG).len(), 2);
    tap(&app, IG, fixtures::CONTACT_ID, "blocked", &token, false).await;
    assert_eq!(sends(&app, IG).len(), 2);
    let mut tx = dmchat_db::account::begin(&app.pool, a.account)
        .await
        .unwrap();
    let rows: Vec<(String, i32, bool)> =
        sqlx::query_as("SELECT status, wait_seq, private_reply_used FROM run WHERE account_id=$1")
            .bind(a.account)
            .fetch_all(&mut *tx)
            .await
            .unwrap();
    assert_eq!(rows, vec![("completed".into(), 1, true)]);
    let taps: Vec<(String, String, Option<String>, bool)> = sqlx::query_as(
        "SELECT m.mid, m.status, m.hold_reason, m.run_id IS NOT DISTINCT FROM r.id
           FROM message_event m, run r WHERE m.account_id = $1 ORDER BY m.mid DESC",
    )
    .bind(a.account)
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    assert_eq!(
        taps,
        [
            ("resume".into(), "continued_run".into(), None, true),
            (
                "blocked".into(),
                "recorded".into(),
                Some("max_runs_per_hour".into()),
                false
            ),
        ]
    );
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn welcome_taps_are_recorded_during_pause_and_after_deactivation_or_deletion(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let a = owner(&app, "portfolio", IG).await;
    let (id, token) = welcome(&app, &a).await;
    let uri = a.uri(&format!("/automations/{id}"));
    let echo = fixtures::echo(IG, fixtures::CONTACT_ID, "owner", "Hi");
    assert_eq!(app.post_webhook(&echo).await.status, 200);
    app.drain_jobs().await;
    app.advance(Duration::minutes(1));
    app.drain_jobs().await;
    tap(&app, IG, fixtures::CONTACT_ID, "paused", &token, false).await;

    app.advance(Duration::days(2));
    let inactive = app
        .with_cookie("POST", &format!("{uri}/deactivate"), &a.cookie)
        .await;
    assert_eq!(inactive.status, 200);
    tap(&app, IG, fixtures::CONTACT_ID, "inactive", &token, false).await;

    assert_eq!(app.with_cookie("DELETE", &uri, &a.cookie).await.status, 204);
    tap(&app, IG, fixtures::CONTACT_ID, "deleted", &token, false).await;
    assert_eq!(sends(&app, IG).len(), 1);
    let mut tx = dmchat_db::account::begin(&app.pool, a.account)
        .await
        .unwrap();
    let recorded: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT mid, hold_reason FROM message_event
          WHERE account_id = $1 AND kind = 'tap' AND status = 'recorded' ORDER BY mid",
    )
    .bind(a.account)
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    assert_eq!(
        recorded,
        [
            ("deleted".into(), Some("inactive_automation".into())),
            ("inactive".into(), Some("inactive_automation".into())),
            ("paused".into(), Some("paused".into())),
        ]
    );
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn welcome_tap_supersedes_another_run_and_counts_previous_steps(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let a = owner(&app, "portfolio", IG).await;
    let (_, token) = welcome(&app, &a).await;
    app.advance(Duration::seconds(5));
    comment(&app, IG, Comment::new("another", "link")).await;
    let sent = sends(&app, IG);
    let second = &sent[1].body.as_ref().unwrap()["message"]["attachment"]["payload"]["buttons"][0]
        ["payload"];
    let mut tx = dmchat_db::account::begin(&app.pool, a.account)
        .await
        .unwrap();
    sqlx::query(
        "UPDATE run SET status = 'waiting_delay', ended_at = NULL
                  WHERE account_id = $1 AND origin_comment_id = 'another'",
    )
    .bind(a.account)
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    tap(&app, IG, fixtures::CONTACT_ID, "old", &token, false).await;
    assert_eq!(sends(&app, IG).len(), 3);
    let mut tx = dmchat_db::account::begin(&app.pool, a.account)
        .await
        .unwrap();
    let reason: String = sqlx::query_scalar(
        "SELECT cancel_reason FROM run WHERE account_id = $1 AND origin_comment_id = 'another'",
    )
    .bind(a.account)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    assert_eq!(reason, "superseded");
    sqlx::query("UPDATE account SET max_steps_per_run = 1 WHERE id = $1")
        .bind(a.account)
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    // The superseded button is still an entry point for a new run.
    tap(
        &app,
        IG,
        fixtures::CONTACT_ID,
        "second",
        second.as_str().unwrap(),
        false,
    )
    .await;
    assert_eq!(sends(&app, IG).len(), 4);
    let mut tx = dmchat_db::account::begin(&app.pool, a.account)
        .await
        .unwrap();
    sqlx::query(
        "UPDATE run SET status = 'waiting_delay', ended_at = NULL
                  WHERE account_id = $1 AND origin_comment_id = 'welcome-comment'",
    )
    .bind(a.account)
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    tap(&app, IG, fixtures::CONTACT_ID, "over-limit", &token, false).await;
    assert_eq!(sends(&app, IG).len(), 4);
    let mut tx = dmchat_db::account::begin(&app.pool, a.account)
        .await
        .unwrap();
    let reason:String=sqlx::query_scalar(
        "SELECT cancel_reason FROM run WHERE account_id = $1 AND origin_comment_id = 'welcome-comment'",
    ).bind(a.account).fetch_one(&mut *tx).await.unwrap();
    assert_eq!(reason, "max_steps_per_run");
}

async fn live_public_actions(app: &TestApp, owner: &Owner) {
    let draft = create(app, owner).await;
    let id = draft["id"].as_str().unwrap();
    let saved = app
        .send_json(
            "PUT",
            &owner.uri(&format!("/automations/{id}")),
            &owner.cookie,
            &json!({
                "toggles": {"like_comment": true, "public_reply": true},
                "answers": link_answers(json!({
                    "include_replies": true, "exclude_keywords": ["no"],
                    "public_reply_variants": ["Check your DMs", "Sent", "Link sent!"]
                }))
            }),
        )
        .await;
    assert_eq!(saved.status, 200, "{}", saved.text());
    assert_eq!(
        activate(app, owner, id, saved.json()["revision"].as_i64().unwrap())
            .await
            .status,
        200
    );
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn only_public_replies_share_the_root_of_a_thread(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    live_public_actions(&app, &owner).await;
    // Deliver the first run before the same contact's next comment
    // supersedes whatever it still has queued.
    comment(&app, IG, Comment::new("root", "link")).await;
    deliver_paced(&app).await;
    comment(&app, IG, Comment::new("child", "link").reply_to("root")).await;
    deliver_paced(&app).await;
    assert_eq!(
        app.graph.calls_to(GraphMethod::Post, "/root/replies").len(),
        2
    );
    assert!(
        app.graph
            .calls_to(GraphMethod::Post, "/child/replies")
            .is_empty()
    );
    let likes = app
        .graph
        .calls_to(GraphMethod::Post, &format!("/{IG}/likes"));
    let messages = sends(&app, IG);
    for (index, id) in ["root", "child"].into_iter().enumerate() {
        assert_eq!(likes[index].body, Some(json!({"comment_id": id})));
        assert_eq!(
            messages[index].body.as_ref().unwrap()["recipient"],
            json!({"comment_id": id})
        );
    }
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn like_and_public_reply_precede_private_reply_and_never_loop(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    live_public_actions(&app, &owner).await;
    let before = app.graph.calls().len();
    comment(&app, IG, Comment::new("c1", "NO link")).await;
    assert_eq!(app.graph.calls().len(), before);
    app.graph
        .respond(GraphMethod::Post, "/parent/replies", json!({"id": "c3"}));
    for _ in 0..2 {
        comment(&app, IG, Comment::new("c2", "link").reply_to("parent")).await;
    }
    // All three calls must complete without advancing the fake clock.
    let calls = app.graph.calls();
    let actions = &calls[before..];
    assert_eq!(actions.len(), 3);
    assert!(actions.iter().all(|r| r.method == GraphMethod::Post));
    assert_eq!(actions[0].path, format!("/{IG}/likes"));
    assert_eq!(actions[0].body, Some(json!({"comment_id": "c2"})));
    assert_eq!(actions[1].path, "/parent/replies");
    assert_eq!(actions[1].body, Some(json!({"message": "Link sent!"})));
    assert_eq!(actions[2].path, format!("/{IG}/messages"));
    assert_eq!(
        actions[2].body.as_ref().unwrap()["recipient"],
        json!({"comment_id": "c2"})
    );

    comment(
        &app,
        IG,
        Comment::new("c3", "Link sent!").by(IG).reply_to("parent"),
    )
    .await;
    assert_eq!(app.graph.calls().len(), calls.len());
    let mut tx = dmchat_db::account::begin(&app.pool, owner.account)
        .await
        .unwrap();
    let runs: i64 = sqlx::query_scalar("SELECT count(*) FROM run")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(runs, 1);
    let targets: Vec<(String, String)> = sqlx::query_as(
        "SELECT kind, comment_id FROM outbound_message WHERE status = 'sent' ORDER BY kind",
    )
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    assert_eq!(
        targets,
        [
            ("like".into(), "c2".into()),
            ("private_reply".into(), "c2".into()),
            ("public_reply".into(), "parent".into()),
        ]
    );
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn private_reply_waits_for_a_retried_public_reply_without_a_like(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    let draft = create(&app, &owner).await;
    let id = draft["id"].as_str().unwrap();
    let saved = app.send_json("PUT", &owner.uri(&format!("/automations/{id}")), &owner.cookie,
        &json!({"toggles": {"public_reply": true}, "answers": link_answers(json!({"public_reply_variants": ["One","Two"]}))})).await;
    assert_eq!(
        activate(&app, &owner, id, saved.json()["revision"].as_i64().unwrap())
            .await
            .status,
        200
    );
    let before = app.graph.calls().len();
    app.graph
        .fail(GraphMethod::Post, "/c1/replies", graph_error(4, None));
    comment(&app, IG, Comment::new("c1", "link")).await;
    assert_eq!(app.graph.calls().len(), before + 1);
    assert!(sends(&app, IG).is_empty());
    app.advance(Duration::minutes(1));
    app.drain_jobs().await;
    deliver_paced(&app).await;
    let calls = app.graph.calls();
    let actions = &calls[before..];
    assert_eq!(actions.len(), 3);
    assert_eq!(actions[0].path, "/c1/replies");
    assert_eq!(actions[0], actions[1]);
    assert_eq!(actions[2].path, format!("/{IG}/messages"));
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn public_reply_requires_one_to_three_nonblank_variants_only_when_enabled(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    let draft = create(&app, &owner).await;
    let id = draft["id"].as_str().unwrap();
    for (variants, status) in [
        (json!([]), 422),
        (json!(["a", " "]), 422),
        (json!(["a", "b", "c", "d"]), 422),
        (json!(["ok", "📩".repeat(2201)]), 422),
        (json!(["📩".repeat(2200)]), 200),
    ] {
        let saved = app.send_json("PUT", &owner.uri(&format!("/automations/{id}")), &owner.cookie,
            &json!({"toggles": {"public_reply": true}, "answers": link_answers(json!({"public_reply_variants": variants}))})).await;
        assert_eq!(saved.status, status, "{}", saved.text());
        if status == 422 {
            assert_eq!(saved.json()["errors"][0]["field"], "public_reply_variants");
        }
    }
    assert_eq!(
        save(
            &app,
            &owner,
            id,
            &link_answers(json!({"public_reply_variants": []}))
        )
        .await
        .status,
        200
    );
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_matching_root_comment_gets_one_private_reply_with_the_link(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    live_automation(&app, &owner, json!({})).await;
    let before = app.graph.calls().len();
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

    assert_eq!(app.graph.calls().len(), before + 1);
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

    app.advance(Duration::seconds(5));
    app.drain_jobs().await;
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

    app.advance(Duration::seconds(5));
    app.drain_jobs().await;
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
        created["answers"]["welcome_button_title"],
        "Me envie o link"
    );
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
    assert_eq!(activate(&app, &owner, id, 0).await.status, 422);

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

    let active = activate(&app, &owner, &id, saved["revision"].as_i64().unwrap())
        .await
        .json();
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
    app.advance(Duration::seconds(5));
    app.drain_jobs().await;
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
    app.advance(Duration::seconds(5));
    app.drain_jobs().await;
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
        ("POST", foreign(&format!("{automation}/activate"))),
    ] {
        let body = json!({"toggles": {}, "answers": link_answers(json!({})),
                          "template_id": "comment-to-dm-link", "language": "en",
                          "revision": 1});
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
    assert_eq!(activate(&app, &a, &b_automation, 1).await.status, 404);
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

// ---- Regressions from review --------------------------------------------

fn session_id(cookie: &str) -> Uuid {
    cookie.strip_prefix("session=").unwrap().parse().unwrap()
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_sign_in_cannot_reassign_an_account_while_a_request_uses_its_grant(pool: PgPool) {
    use dmchat_db::session::{self, Access};
    use std::sync::atomic::{AtomicBool, Ordering};

    let app = TestApp::new(pool).await;
    let old = owner(&app, "business-a", IG).await;
    let Access::Granted(mut tx) = session::authorize(
        &app.pool,
        session_id(&old.cookie),
        old.account,
        app.clock_now(),
    )
    .await
    .unwrap() else {
        panic!("the session grants its Account");
    };
    let released = AtomicBool::new(false);
    let holder = async {
        // While the request holds its grant, the credentials it reads are the
        // granting business's, however long another sign-in has been waiting.
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        let credentials = dmchat_db::account::credentials(&mut tx, old.account)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(credentials.business, "business-a");
        released.store(true, Ordering::SeqCst);
        tx.commit().await.unwrap();
    };
    let takeover = async {
        let cookie = app.sign_in("business-b", &[IG]).await;
        // The reassignment only went through after the request finished.
        assert!(released.load(Ordering::SeqCst));
        cookie
    };
    let (_, _new_cookie) = tokio::join!(holder, takeover);

    // Afterwards the old session holds no grant and never reaches Meta.
    let media_calls = app
        .graph
        .calls_to(GraphMethod::Get, &format!("/{IG}/media"))
        .len();
    assert_eq!(
        app.with_cookie("GET", &old.uri("/media"), &old.cookie)
            .await
            .status,
        404
    );
    assert_eq!(
        app.with_cookie("GET", &old.uri("/automations"), &old.cookie)
            .await
            .status,
        404
    );
    assert_eq!(
        app.graph
            .calls_to(GraphMethod::Get, &format!("/{IG}/media"))
            .len(),
        media_calls
    );
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn tenant_rows_cannot_reference_another_accounts_channel_account(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let a = app.seed_instagram_account(IG).await;
    let b = app.seed_instagram_account(OTHER_IG).await;
    let mut tx = dmchat_db::account::begin(&app.pool, a.account_id)
        .await
        .unwrap();
    let contact = Uuid::new_v4();
    sqlx::query("INSERT INTO contact (id, account_id, created_at) VALUES ($1, $2, now())")
        .bind(contact)
        .bind(a.account_id)
        .execute(&mut *tx)
        .await
        .unwrap();
    // B's channel account is invisible to A...
    let visible: i64 = sqlx::query_scalar("SELECT count(*) FROM channel_account")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(visible, 1);
    // ...and no A row may point at it.
    let inserts = [
        "INSERT INTO contact_identity (id, account_id, contact_id, channel_account_id, external_id, created_at)
         VALUES (gen_random_uuid(), $1, $2, $3, '9000000000000001', now())",
        "INSERT INTO comment_event (id, account_id, channel_account_id, contact_id, comment_id, media_id, text, received_at)
         VALUES (gen_random_uuid(), $1, $3, $2, '18000000000000001', '8000000000000001', 'link', now())",
        "INSERT INTO outbound_message (id, account_id, channel_account_id, contact_id, kind, idempotency_key, created_at)
         VALUES (gen_random_uuid(), $1, $3, $2, 'message', gen_random_uuid()::text, now())",
    ];
    for sql in inserts {
        let mut attempt = sqlx::Connection::begin(&mut *tx).await.unwrap();
        let error = sqlx::query(sql)
            .bind(a.account_id)
            .bind(contact)
            .bind(b.channel_account_id)
            .execute(&mut *attempt)
            .await
            .expect_err(sql);
        assert_eq!(
            error.as_database_error().and_then(|e| e.code()).as_deref(),
            Some("23503"),
            "{sql}: {error}"
        );
        attempt.rollback().await.unwrap();
        // The same row pointing at A's own channel account is accepted.
        let mut attempt = sqlx::Connection::begin(&mut *tx).await.unwrap();
        sqlx::query(sql)
            .bind(a.account_id)
            .bind(contact)
            .bind(a.channel_account_id)
            .execute(&mut *attempt)
            .await
            .unwrap();
        attempt.rollback().await.unwrap();
    }
    tx.rollback().await.unwrap();
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_run_follows_the_version_its_trigger_was_published_with(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    let id = live_automation(&app, &owner, json!({"post_scope": "any", "media_id": null})).await;

    // A comment matches the live trigger...
    let mut routing = dmchat_db::account::begin(&app.pool, owner.account)
        .await
        .unwrap();
    let matched = dmchat_db::automation::live_comment_triggers(&mut routing, owner.account)
        .await
        .unwrap();
    assert_eq!(matched[0].keywords, ["link"]);

    // ...then a publish changes both the keyword and the link...
    let mut answers = link_answers(json!({"post_scope": "any", "media_id": null}));
    answers["keywords"] = json!(["guide"]);
    answers["link_buttons"] = json!([{"title": "Shop", "url": "https://example.com/new"}]);
    let saved = save(&app, &owner, &id, &answers).await.json();
    let published = activate(&app, &owner, &id, saved["revision"].as_i64().unwrap()).await;
    assert_eq!(published.json()["live_version"], 2);

    // ...and the run still gets the version that matched: the old link.
    let flow = dmchat_db::automation::flow_version(
        &mut routing,
        owner.account,
        matched[0].flow_version_id,
    )
    .await
    .unwrap()
    .unwrap();
    routing.commit().await.unwrap();
    assert!(flow.to_string().contains("https://example.com/guide"));
    assert!(!flow.to_string().contains("https://example.com/new"));

    // New comments see the new trigger and version together.
    comment(&app, IG, Comment::new("18000000000000001", "guide")).await;
    let sent = sends(&app, IG);
    assert_eq!(sent.len(), 1);
    assert!(
        sent[0]
            .body
            .as_ref()
            .unwrap()
            .to_string()
            .contains("https://example.com/new")
    );
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn activation_refuses_a_draft_that_no_longer_matches_its_answers(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    let created = create(&app, &owner).await;
    let id = created["id"].as_str().unwrap();
    let answers = link_answers(json!({}));
    let saved = save(&app, &owner, id, &answers).await.json();
    let revision = saved["revision"].as_i64().unwrap();

    // Simulate drift without changing the revision or making the answers invalid.
    let mut tx = dmchat_db::account::begin(&app.pool, owner.account)
        .await
        .unwrap();
    let changed = sqlx::query(
        "UPDATE automation SET draft_flow = '{}'::jsonb WHERE account_id = $1 AND id = $2",
    )
    .bind(owner.account)
    .bind(Uuid::parse_str(id).unwrap())
    .execute(&mut *tx)
    .await
    .unwrap();
    assert_eq!(changed.rows_affected(), 1);
    tx.commit().await.unwrap();

    assert_eq!(activate(&app, &owner, id, revision).await.status, 409);
    comment(&app, IG, Comment::new("before-save", "link")).await;
    assert!(sends(&app, IG).is_empty());
    let repaired = save(&app, &owner, id, &answers).await.json();
    let active = activate(&app, &owner, id, repaired["revision"].as_i64().unwrap()).await;
    assert_eq!(active.json()["live_version"], 1);
    comment(&app, IG, Comment::new("after-save", "link")).await;
    assert_eq!(sends(&app, IG).len(), 1);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn activate_publishes_only_the_revision_it_names(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    let id = create(&app, &owner).await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let first = save(&app, &owner, &id, &link_answers(json!({})))
        .await
        .json();
    // Another tab saves a keyword-only change before this tab activates.
    let second = save(
        &app,
        &owner,
        &id,
        &link_answers(json!({"keywords": ["guide"]})),
    )
    .await
    .json();
    assert_eq!(second["revision"], first["revision"].as_i64().unwrap() + 1);

    let stale = activate(&app, &owner, &id, first["revision"].as_i64().unwrap()).await;
    assert_eq!(stale.status, 409);
    let detail = app
        .with_cookie(
            "GET",
            &owner.uri(&format!("/automations/{id}")),
            &owner.cookie,
        )
        .await
        .json();
    assert_eq!(detail["status"], "draft");

    let live = activate(&app, &owner, &id, second["revision"].as_i64().unwrap())
        .await
        .json();
    assert_eq!(live["has_unpublished_changes"], false);
    comment(&app, IG, Comment::new("18000000000000001", "link")).await;
    comment(&app, IG, Comment::new("18000000000000002", "guide")).await;
    let recipients: Vec<Value> = sends(&app, IG)
        .into_iter()
        .map(|r| r.body.unwrap()["recipient"]["comment_id"].clone())
        .collect();
    assert_eq!(recipients, [json!("18000000000000002")]);
}

/// `(comment id, contact partition)` of every queued `process_comment`, in
/// queue order.
async fn queued_comments(app: &TestApp, account: Uuid) -> Vec<(String, String)> {
    let mut tx = dmchat_db::account::begin(&app.pool, account).await.unwrap();
    sqlx::query_as(
        "SELECT c.comment_id, j.partition_key FROM job j
           JOIN comment_event c ON c.id = (j.payload->>'comment_event_id')::uuid
          WHERE j.kind = 'process_comment' AND j.account_id = $1 ORDER BY j.id",
    )
    .bind(account)
    .fetch_all(&mut *tx)
    .await
    .unwrap()
}

fn batch(comments: &[(&str, &str)]) -> Value {
    fixtures::delivery(
        comments
            .iter()
            .map(|(id, author)| Comment::new(id, "link").by(author).entry(IG))
            .collect(),
    )
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn deliveries_fan_out_in_arrival_order_even_when_a_worker_stalls(pool: PgPool) {
    const X: &str = "9000000000000001";
    const Y: &str = "9000000000000002";
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    app.drain_jobs().await;

    app.post_webhook(&batch(&[("c1", X), ("c2", Y)])).await;
    app.post_webhook(&batch(&[("c3", Y), ("c4", X)])).await;
    // Worker A claims the first delivery and stalls.
    let stalled = dmchat_jobs::claim(&app.pool, app.clock_now(), dmchat_worker::LEASE)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stalled.kind, dmchat_jobs::kind::PROCESS_RAW_EVENT);
    // Worker B must not dispatch the later delivery first.
    let other = dmchat_worker::run_once(&app.worker_context())
        .await
        .unwrap();
    assert!(other.is_none(), "{other:?}");

    // Once A's lease expires the deliveries are dispatched in order.
    app.advance(Duration::minutes(6));
    app.drain_jobs().await;
    let queued = queued_comments(&app, owner.account).await;
    let ids: Vec<&str> = queued.iter().map(|(c, _)| c.as_str()).collect();
    assert_eq!(ids, ["c1", "c2", "c3", "c4"]);
    // One partition per contact: X's and Y's work can run in parallel.
    assert_eq!(queued[0].1, queued[3].1);
    assert_eq!(queued[1].1, queued[2].1);
    assert_ne!(queued[0].1, queued[1].1);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn two_workers_on_reverse_order_batches_neither_deadlock_nor_reorder(pool: PgPool) {
    const X: &str = "9000000000000001";
    const Y: &str = "9000000000000002";
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    live_automation(&app, &owner, json!({"post_scope": "any", "media_id": null})).await;
    app.drain_jobs().await;
    for round in 0..5 {
        let (a, b, c, d) = (
            format!("a{round}"),
            format!("b{round}"),
            format!("c{round}"),
            format!("d{round}"),
        );
        app.post_webhook(&batch(&[(&a, X), (&b, Y)])).await;
        app.post_webhook(&batch(&[(&c, Y), (&d, X)])).await;
    }
    let work = |ctx: dmchat_worker::WorkerContext| async move {
        while let Some(handled) = dmchat_worker::run_once(&ctx).await.unwrap() {
            assert!(handled.result.is_ok(), "{handled:?}");
        }
    };
    tokio::time::timeout(std::time::Duration::from_secs(20), async {
        tokio::join!(work(app.worker_context()), work(app.worker_context()))
    })
    .await
    .expect("no deadlock");
    app.drain_jobs().await;

    let queued = queued_comments(&app, owner.account).await;
    let ids: Vec<String> = queued.iter().map(|(c, _)| c.clone()).collect();
    let expected: Vec<String> = (0..5)
        .flat_map(|r| ["a", "b", "c", "d"].map(|p| format!("{p}{r}")))
        .collect();
    assert_eq!(ids, expected);
    deliver_paced(&app).await;
    // Every comment got its run; a reply still queued when the same contact's
    // next run started was withdrawn (superseded, ADR-0003), and each
    // contact's last comment was answered.
    let mut tx = dmchat_db::account::begin(&app.pool, owner.account)
        .await
        .unwrap();
    let outbox: Vec<(String, String, Option<String>)> = sqlx::query_as(
        "SELECT comment_id, status, error_reason FROM outbound_message ORDER BY comment_id",
    )
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    assert_eq!(outbox.len(), 20);
    for (comment, status, reason) in &outbox {
        let last = comment == "c4" || comment == "d4";
        match (status.as_str(), reason.as_deref()) {
            ("sent", None) => {}
            ("failed", Some("superseded")) if !last => {}
            other => panic!("{comment}: {other:?}"),
        }
    }
    let sent = outbox.iter().filter(|(_, s, _)| s == "sent").count();
    assert_eq!(sends(&app, IG).len(), sent);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_late_duplicate_does_not_change_the_contact(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    let first = Comment::new("18000000000000001", "hello").named("old_name");
    comment(&app, IG, first.clone()).await;
    app.advance(Duration::hours(1));
    let newer_at = app.clock_now();
    comment(
        &app,
        IG,
        Comment::new("18000000000000002", "hi again").named("new_name"),
    )
    .await;

    // Meta redelivers the older comment much later.
    app.advance(Duration::hours(1));
    comment(&app, IG, first).await;

    let mut tx = dmchat_db::account::begin(&app.pool, owner.account)
        .await
        .unwrap();
    let (username, last_inbound): (String, chrono::DateTime<chrono::Utc>) = sqlx::query_as(
        "SELECT i.username, c.last_inbound_at FROM contact_identity i
           JOIN contact c ON c.id = i.contact_id",
    )
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    assert_eq!(username, "new_name");
    assert_eq!(last_inbound, newer_at);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn dispatch_backoff_only_blocks_the_affected_instagram_account(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let a = owner(&app, "a", IG).await;
    let b = owner(&app, "b", OTHER_IG).await;
    app.drain_jobs().await;
    app.post_webhook(&fixtures::comment(IG, "first", "link"))
        .await;
    let first = dmchat_jobs::claim(&app.pool, app.clock_now(), dmchat_worker::LEASE)
        .await
        .unwrap()
        .unwrap();
    dmchat_jobs::fail(&app.pool, &first, "dispatch failed", app.clock_now())
        .await
        .unwrap();

    app.post_webhook(&fixtures::delivery(vec![
        fixtures::comment_entry(IG, "second", "link"),
        fixtures::comment_entry(OTHER_IG, "independent", "link"),
    ]))
    .await;
    app.post_webhook(&fixtures::comment(OTHER_IG, "later", "link"))
        .await;
    app.drain_jobs().await;
    assert!(queued_comments(&app, a.account).await.is_empty());
    let ids = |rows: Vec<(String, String)>| rows.into_iter().map(|row| row.0).collect::<Vec<_>>();
    assert_eq!(
        ids(queued_comments(&app, b.account).await),
        ["independent", "later"]
    );
    app.advance(Duration::seconds(10));
    app.drain_jobs().await;
    assert_eq!(
        ids(queued_comments(&app, a.account).await),
        ["first", "second"]
    );
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn losing_the_send_result_never_repeats_the_graph_call(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    live_automation(&app, &owner, json!({})).await;
    // Abort the transaction after Graph accepts the request. The reservation
    // must survive even though the success and job completion roll back.
    sqlx::raw_sql(
        "CREATE FUNCTION lose_result() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN RAISE EXCEPTION 'lost result'; END $$;
        CREATE TRIGGER lose_result BEFORE UPDATE ON outbound_message
        FOR EACH ROW WHEN (NEW.status = 'sent') EXECUTE FUNCTION lose_result()",
    )
    .execute(&app.migrator)
    .await
    .unwrap();
    comment(&app, IG, Comment::new("crash", "link")).await;
    assert_eq!(sends(&app, IG).len(), 1);
    sqlx::query("DROP TRIGGER lose_result ON outbound_message")
        .execute(&app.migrator)
        .await
        .unwrap();
    app.advance(Duration::minutes(6));
    app.drain_jobs().await;
    assert_eq!(sends(&app, IG).len(), 1);
    let mut tx = dmchat_db::account::begin(&app.pool, owner.account)
        .await
        .unwrap();
    let row: (String, String) = sqlx::query_as("SELECT status, error_reason FROM outbound_message")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(
        row,
        (
            "failed".into(),
            "delivery unknown after interrupted send".into()
        )
    );
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn permanent_rejections_end_the_message_and_leave_the_run_completed(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    live_automation(&app, &owner, json!({})).await;
    for (code, subcode, reason) in [
        (551, None, "contact blocked the account"),
        (200, Some(1_545_041), "contact unavailable"),
        (10, Some(2_534_022), "messaging window closed"),
        (10, Some(2_018_278), "messaging window closed"),
        (-1, Some(2_534_023), "private reply already used"),
    ] {
        let id = format!("comment-{code}-{subcode:?}");
        app.graph.fail(
            GraphMethod::Post,
            &format!("/{IG}/messages"),
            graph_error(code, subcode),
        );
        comment(&app, IG, Comment::new(&id, "link")).await;
        app.advance(Duration::minutes(5));
        app.drain_jobs().await;
        let mut tx = dmchat_db::account::begin(&app.pool, owner.account)
            .await
            .unwrap();
        let row: (String, String, i64, Option<i64>, String) = sqlx::query_as(
            "SELECT r.status, m.status, error_code, error_subcode, error_reason
             FROM outbound_message m JOIN run r ON m.run_id=r.id WHERE m.comment_id=$1",
        )
        .bind(id)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
        assert_eq!(
            row,
            (
                "completed".into(),
                "failed".into(),
                code,
                subcode,
                reason.into()
            )
        );
    }
    assert_eq!(sends(&app, IG).len(), 5);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn five_server_errors_exhaust_exponential_backoff_and_record_the_reason(pool: PgPool) {
    assert_exhausted(pool, 503, "Instagram temporarily unavailable").await;
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn throttling_backs_off_for_an_hour_before_failing(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    live_automation(&app, &owner, json!({})).await;
    for _ in 0..20 {
        app.graph.fail(
            GraphMethod::Post,
            &format!("/{IG}/messages"),
            dmchat_channel_instagram::graph::GraphError::Api {
                usage: Default::default(),
                http_status: 429,
                code: 999,
                subcode: Some(123),
                message: "synthetic".into(),
            },
        );
    }
    comment(&app, IG, Comment::new("failure", "link")).await;
    app.advance(Duration::seconds(29));
    app.drain_jobs().await;
    assert_eq!(sends(&app, IG).len(), 1);
    // The last 15-minute account pause extends 30 seconds past the budget.
    for (index, delay) in [30, 60, 120, 240, 480, 900, 900, 900]
        .into_iter()
        .enumerate()
    {
        app.advance(Duration::seconds(if index == 0 { 1 } else { delay }));
        app.drain_jobs().await;
        assert_eq!(sends(&app, IG).len(), index + 2);
        if index < 7 {
            assert_eq!(delivery(&app, &owner, "failure").await.0, "pending");
        }
    }
    app.advance(Duration::hours(2));
    app.drain_jobs().await;
    assert_eq!(sends(&app, IG).len(), 9);
    let mut tx = dmchat_db::account::begin(&app.pool, owner.account)
        .await
        .unwrap();
    let row: (String, i64, i64, String) =
        sqlx::query_as("SELECT status,error_code,error_subcode,error_reason FROM outbound_message")
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    assert_eq!(
        row,
        (
            "failed".into(),
            999,
            123,
            "Instagram rate limit reached".into()
        )
    );
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn reported_wait_is_capped_at_one_day_even_with_little_budget_left(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "a", IG).await;
    live_automation(&app, &owner, json!({})).await;
    for minutes in [40, u64::MAX, 1] {
        app.graph.fail(
            GraphMethod::Post,
            &format!("/{IG}/messages"),
            throttled(613, minutes),
        );
    }
    comment(&app, IG, Comment::new("limited", "link")).await;
    for (attempts, minutes) in [(1, 40), (2, 24 * 60)] {
        app.advance(Duration::seconds(minutes * 60 - 1));
        app.drain_jobs().await;
        assert_eq!(sends(&app, IG).len(), attempts);
        app.advance(Duration::seconds(1));
        app.drain_jobs().await;
        assert_eq!(sends(&app, IG).len(), attempts + 1);
    }
    assert_eq!(delivery(&app, &owner, "limited").await.0, "failed");
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn queued_message_gets_its_own_budget_after_a_shared_pause(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "a", IG).await;
    live_automation(&app, &owner, json!({})).await;
    let path = format!("/{IG}/messages");
    app.graph
        .fail(GraphMethod::Post, &path, throttled(613, 180));
    comment(&app, IG, Comment::new("first", "link")).await;
    app.advance(Duration::minutes(1));
    comment(
        &app,
        IG,
        Comment::new("queued", "link").by("9000000000000002"),
    )
    .await;
    for minutes in [59, 60, 59] {
        app.advance(Duration::minutes(minutes));
        app.drain_jobs().await;
        assert_eq!(sends(&app, IG).len(), 1);
    }
    // The queued send is due before the first message's retry. Its first
    // rejection starts its own budget even after nearly three hours in line.
    app.graph.fail(GraphMethod::Post, &path, throttled(613, 1));
    app.advance(Duration::minutes(1));
    app.drain_jobs().await;
    assert_eq!(sends(&app, IG).len(), 2);
    assert_eq!(delivery(&app, &owner, "queued").await.0, "pending");
    app.advance(Duration::minutes(1));
    app.drain_jobs().await;
    app.advance(Duration::seconds(10));
    app.drain_jobs().await;
    for id in ["first", "queued"] {
        assert_eq!(delivery(&app, &owner, id).await.0, "sent");
    }
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn final_throttle_pauses_the_account_and_applies_app_backoff(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let a = owner(&app, "a", IG).await;
    let b = owner(&app, "b", OTHER_IG).await;
    live_automation(&app, &a, json!({})).await;
    live_automation(&app, &b, json!({})).await;
    let path = format!("/{IG}/messages");
    app.graph
        .fail(GraphMethod::Post, &path, throttled(613, 60))
        .fail(GraphMethod::Post, &path, throttled(4, 45));
    comment(&app, IG, Comment::new("limited", "link")).await;
    app.advance(Duration::hours(1));
    app.drain_jobs().await;
    assert_eq!(delivery(&app, &a, "limited").await.0, "failed");
    comment(
        &app,
        IG,
        Comment::new("next", "link").by("9000000000000002"),
    )
    .await;
    comment(&app, OTHER_IG, Comment::new("other", "link")).await;
    app.advance(Duration::seconds(59));
    app.drain_jobs().await;
    assert!(sends(&app, OTHER_IG).is_empty());
    app.advance(Duration::seconds(1));
    app.drain_jobs().await;
    assert_eq!(delivery(&app, &b, "other").await.0, "sent");
    app.advance(Duration::seconds(44 * 60 - 1));
    app.drain_jobs().await;
    assert_eq!(sends(&app, IG).len(), 2);
    app.advance(Duration::seconds(1));
    app.drain_jobs().await;
    assert_eq!(delivery(&app, &a, "next").await.0, "sent");
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn two_workers_share_one_burst_and_refill_one_call_per_interval(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let a = owner(&app, "a", IG).await;
    live_automation(&app, &a, json!({})).await;
    let entries = (0..10)
        .map(|i| {
            Comment::new(&format!("comment-{i}"), "link")
                .by(&format!("contact-{i}"))
                .entry(IG)
        })
        .collect();
    assert_eq!(
        app.post_webhook(&fixtures::delivery(entries)).await.status,
        200
    );
    tokio::join!(app.drain_jobs(), app.drain_jobs());
    // Contention on the account row can postpone a claim by one second.
    app.advance(Duration::seconds(1));
    app.drain_jobs().await;
    assert_eq!(sends(&app, IG).len(), 5);
    app.advance(Duration::milliseconds(3999));
    for expected in 6..=10 {
        app.drain_jobs().await;
        assert_eq!(sends(&app, IG).len(), expected - 1);
        app.advance(Duration::milliseconds(1));
        tokio::join!(app.drain_jobs(), app.drain_jobs());
        assert_eq!(sends(&app, IG).len(), expected);
        app.advance(Duration::milliseconds(4999));
    }
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn business_estimate_does_not_extend_app_wide_backoff(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let a = owner(&app, "a", IG).await;
    let b = owner(&app, "b", OTHER_IG).await;
    live_automation(&app, &a, json!({})).await;
    live_automation(&app, &b, json!({})).await;
    app.graph.fail(
        GraphMethod::Post,
        &format!("/{IG}/messages"),
        throttled(4, 3),
    );
    comment(&app, IG, Comment::new("throttled", "link")).await;
    comment(&app, OTHER_IG, Comment::new("held", "link")).await;
    assert!(sends(&app, OTHER_IG).is_empty());
    app.advance(Duration::seconds(29));
    app.drain_jobs().await;
    assert!(sends(&app, OTHER_IG).is_empty());
    app.advance(Duration::seconds(1));
    app.drain_jobs().await;
    assert_eq!(sends(&app, OTHER_IG).len(), 1);
    comment(&app, OTHER_IG, Comment::new("after", "link")).await;
    assert_eq!(sends(&app, OTHER_IG).len(), 1);
    app.advance(Duration::seconds(5));
    app.drain_jobs().await;
    assert_eq!(sends(&app, OTHER_IG).len(), 2);
    app.advance(Duration::seconds(144));
    app.drain_jobs().await;
    assert_eq!(sends(&app, IG).len(), 1);
    app.advance(Duration::seconds(1));
    app.drain_jobs().await;
    assert_eq!(sends(&app, IG).len(), 2);
    assert_eq!(delivery(&app, &a, "throttled").await.0, "sent");
    assert_eq!(delivery(&app, &b, "held").await.0, "sent");
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_message_that_cannot_be_prepared_fails_with_its_reason(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let a = owner(&app, "business", IG).await;
    live_automation(&app, &a, json!({})).await;
    sqlx::query("UPDATE business_connection SET encrypted_token = '\\x00'::bytea")
        .execute(&app.pool)
        .await
        .unwrap();
    comment(&app, IG, Comment::new("undecryptable", "link")).await;
    assert_eq!(
        delivery(&app, &a, "undecryptable").await,
        (
            "failed".into(),
            Some("cannot decrypt the Business connection token".into())
        )
    );
    assert!(sends(&app, IG).is_empty());
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_database_error_before_the_request_retries_and_never_stays_sending(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let a = owner(&app, "business", IG).await;
    live_automation(&app, &a, json!({})).await;
    // Reading the credentials fails after the reservation was committed.
    sqlx::query("ALTER TABLE business_connection RENAME COLUMN encrypted_token TO hidden")
        .execute(&app.migrator)
        .await
        .unwrap();
    comment(&app, IG, Comment::new("broken", "link")).await;
    assert_eq!(delivery(&app, &a, "broken").await, ("pending".into(), None));
    for delay in [10, 20, 40, 80] {
        app.advance(Duration::seconds(delay));
        app.drain_jobs().await;
    }
    assert_eq!(
        delivery(&app, &a, "broken").await,
        ("failed".into(), Some("could not prepare the send".into()))
    );
    assert!(sends(&app, IG).is_empty());

    sqlx::query("ALTER TABLE business_connection RENAME COLUMN hidden TO encrypted_token")
        .execute(&app.migrator)
        .await
        .unwrap();
    app.advance(Duration::seconds(5));
    comment(&app, IG, Comment::new("fixed", "link")).await;
    assert_eq!(delivery(&app, &a, "fixed").await.0, "sent");
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_missing_channel_account_fails_the_message_instead_of_waiting(pool: PgPool) {
    let app = TestApp::new(pool).await.without_send_burst();
    let a = owner(&app, "business", IG).await;
    live_automation(&app, &a, json!({})).await;
    comment(&app, IG, Comment::new("first", "link")).await;
    // Paced behind the first send, so still queued below.
    comment(&app, IG, Comment::new("orphan", "link").by("different")).await;
    assert_eq!(delivery(&app, &a, "orphan").await.0, "pending");
    let mut tx = app.migrator.begin().await.unwrap();
    sqlx::raw_sql(
        "SET LOCAL app.identity_system = 'on';
         DO $$ DECLARE c text; BEGIN
           FOR c IN SELECT conname FROM pg_constraint
                     WHERE conrelid = 'outbound_message'::regclass
                       AND confrelid = 'channel_account'::regclass LOOP
             EXECUTE format('ALTER TABLE outbound_message DROP CONSTRAINT %I', c);
           END LOOP;
         END $$;
         DELETE FROM channel_account;",
    )
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    app.advance(Duration::minutes(1));
    app.drain_jobs().await;
    assert_eq!(
        delivery(&app, &a, "orphan").await,
        (
            "failed".into(),
            Some("Account has no channel account".into())
        )
    );
    assert_eq!(sends(&app, IG).len(), 1);
}

async fn assert_exhausted(pool: PgPool, http_status: u16, reason: &str) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    live_automation(&app, &owner, json!({})).await;
    for _ in 0..5 {
        app.graph.fail(
            GraphMethod::Post,
            &format!("/{IG}/messages"),
            dmchat_channel_instagram::graph::GraphError::Api {
                usage: Default::default(),
                http_status,
                code: 999,
                subcode: Some(123),
                message: "synthetic".into(),
            },
        );
    }
    comment(&app, IG, Comment::new("failure", "link")).await;
    for (index, delay) in [10, 20, 40, 80].into_iter().enumerate() {
        app.advance(Duration::seconds(delay - 1));
        app.drain_jobs().await;
        assert_eq!(sends(&app, IG).len(), index + 1);
        app.advance(Duration::seconds(1));
        app.drain_jobs().await;
        assert_eq!(sends(&app, IG).len(), index + 2);
    }
    app.advance(Duration::hours(1));
    app.drain_jobs().await;
    assert_eq!(sends(&app, IG).len(), 5);
    let mut tx = dmchat_db::account::begin(&app.pool, owner.account)
        .await
        .unwrap();
    let row: (String, i64, i64, String) =
        sqlx::query_as("SELECT status,error_code,error_subcode,error_reason FROM outbound_message")
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    assert_eq!(row, ("failed".into(), 999, 123, reason.into()));
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_revoked_grant_pauses_all_its_accounts_until_sign_in(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let cookie = app.sign_in("portfolio", &[IG, OTHER_IG]).await;
    let accounts = app
        .with_cookie("GET", "/api/accounts", &cookie)
        .await
        .json();
    for account in accounts.as_array().unwrap() {
        let owner = Owner {
            cookie: cookie.clone(),
            account: account["id"].as_str().unwrap().parse().unwrap(),
        };
        live_automation(&app, &owner, json!({})).await;
    }
    app.graph.fail(
        GraphMethod::Post,
        &format!("/{IG}/messages"),
        graph_error(190, Some(458)),
    );
    app.post_webhook(&fixtures::comment(IG, "first", "link"))
        .await;
    app.post_webhook(&fixtures::comment(OTHER_IG, "second", "link"))
        .await;
    app.drain_jobs().await;
    app.advance(Duration::hours(1));
    app.drain_jobs().await;
    let broken = app
        .with_cookie("GET", "/api/accounts", &cookie)
        .await
        .json();
    assert_eq!(broken.as_array().unwrap().len(), 2);
    assert!(
        broken
            .as_array()
            .unwrap()
            .iter()
            .all(|a| a["disconnected"] == true)
    );
    assert_eq!(sends(&app, IG).len(), 1);
    assert!(sends(&app, OTHER_IG).is_empty());

    let fresh = app.sign_in("portfolio", &[IG, OTHER_IG]).await;
    let restored = app.with_cookie("GET", "/api/accounts", &fresh).await.json();
    assert_eq!(restored, accounts);
    app.drain_jobs().await;
    assert_eq!(sends(&app, IG).len(), 2);
    assert_eq!(sends(&app, OTHER_IG).len(), 1);
    app.graph.fail(
        GraphMethod::Post,
        &format!("/{IG}/messages"),
        graph_error(200, None),
    );
    app.advance(Duration::minutes(1));
    comment(&app, IG, Comment::new("permission", "link")).await;
    assert_eq!(
        app.with_cookie("GET", "/api/accounts", &fresh).await.json()[1]["disconnected"],
        false
    );
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn throttling_slows_only_one_account_and_then_expires(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let a = owner(&app, "a", IG).await;
    let b = owner(&app, "b", OTHER_IG).await;
    live_automation(&app, &a, json!({})).await;
    live_automation(&app, &b, json!({})).await;
    app.graph.fail(
        GraphMethod::Post,
        &format!("/{IG}/messages"),
        graph_error(613, None),
    );
    comment(&app, IG, Comment::new("retry", "link")).await;
    comment(&app, OTHER_IG, Comment::new("other", "link")).await;
    assert_eq!(sends(&app, OTHER_IG).len(), 1);
    app.advance(Duration::seconds(29));
    app.drain_jobs().await;
    assert_eq!(sends(&app, IG).len(), 1);
    app.advance(Duration::seconds(1));
    app.drain_jobs().await;
    assert_eq!(sends(&app, IG).len(), 2);
    app.advance(Duration::seconds(5));
    comment(&app, IG, Comment::new("slower", "link")).await;
    assert_eq!(sends(&app, IG).len(), 2);
    app.advance(Duration::seconds(5));
    app.drain_jobs().await;
    assert_eq!(sends(&app, IG).len(), 3);
    // The half-speed period ends at +60 s without banking a burst.
    app.advance(Duration::seconds(20));
    comment(&app, IG, Comment::new("normal", "link")).await;
    comment(&app, IG, Comment::new("paced", "link")).await;
    assert_eq!(sends(&app, IG).len(), 4);
    app.advance(Duration::seconds(5));
    app.drain_jobs().await;
    assert_eq!(sends(&app, IG).len(), 5);
    app.advance(Duration::minutes(1));
    comment(&app, IG, Comment::new("idle", "link")).await;
    comment(&app, IG, Comment::new("burst", "link")).await;
    assert_eq!(sends(&app, IG).len(), 7);
}

async fn delivery(app: &TestApp, owner: &Owner, comment: &str) -> (String, Option<String>) {
    let mut tx = dmchat_db::account::begin(&app.pool, owner.account)
        .await
        .unwrap();
    sqlx::query_as("SELECT status, error_reason FROM outbound_message WHERE comment_id=$1")
        .bind(comment)
        .fetch_one(&mut *tx)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn permission_denials_and_repeated_grant_errors_cannot_loop(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let a = owner(&app, "business", IG).await;
    live_automation(&app, &a, json!({})).await;
    let path = format!("/{IG}/messages");
    for code in [10, 200, 299] {
        let id = format!("permission-{code}");
        app.graph
            .fail(GraphMethod::Post, &path, graph_error(code, Some(987)));
        comment(&app, IG, Comment::new(&id, "link")).await;
        assert_eq!(
            delivery(&app, &a, &id).await,
            ("failed".into(), Some("not permitted by Instagram".into()))
        );
        app.advance(Duration::seconds(5));
    }
    app.graph
        .fail(GraphMethod::Post, &path, graph_error(102, None))
        .fail(GraphMethod::Post, &path, graph_error(190, None));
    comment(&app, IG, Comment::new("revoked", "link")).await;
    assert_eq!(
        app.with_cookie("GET", "/api/accounts", &a.cookie)
            .await
            .json()[0]["disconnected"],
        true
    );
    app.advance(Duration::seconds(5));
    let fresh = app.sign_in("business", &[IG]).await;
    app.drain_jobs().await;
    assert_eq!(
        delivery(&app, &a, "revoked").await,
        (
            "failed".into(),
            Some("Instagram rejected access again after sign-in".into())
        )
    );
    assert_eq!(
        app.with_cookie("GET", "/api/accounts", &fresh).await.json()[0]["disconnected"],
        false
    );
    app.advance(Duration::seconds(5));
    comment(&app, IG, Comment::new("next", "link")).await;
    assert_eq!(delivery(&app, &a, "next").await.0, "sent");
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn connection_refusal_retries_but_an_ambiguous_transport_failure_does_not(pool: PgPool) {
    use dmchat_channel_instagram::graph::{GraphApi, GraphError, HttpGraphApi};
    let app = TestApp::new(pool).await;
    let a = owner(&app, "business", IG).await;
    live_automation(&app, &a, json!({})).await;
    let path = format!("/{IG}/messages");
    let refused = HttpGraphApi::new("http://127.0.0.1:1")
        .call(GraphRequest::new(GraphMethod::Post, &path, "synthetic"))
        .await
        .unwrap_err();
    app.graph.fail(GraphMethod::Post, &path, refused);
    comment(&app, IG, Comment::new("refused", "link")).await;
    assert_eq!(delivery(&app, &a, "refused").await.0, "pending");
    app.advance(Duration::seconds(10));
    app.drain_jobs().await;
    assert_eq!(delivery(&app, &a, "refused").await.0, "sent");
    app.graph.fail(
        GraphMethod::Post,
        &path,
        GraphError::Transport("response timed out".into()),
    );
    app.advance(Duration::seconds(5));
    comment(&app, IG, Comment::new("ambiguous", "link")).await;
    app.advance(Duration::hours(1));
    app.drain_jobs().await;
    assert_eq!(
        delivery(&app, &a, "ambiguous").await,
        (
            "failed".into(),
            Some("delivery unknown after transport error".into())
        )
    );
    assert_eq!(sends(&app, IG).len(), 3);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_throttled_effect_holds_back_the_later_effects_of_its_contact(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    live_public_actions(&app, &owner).await;
    let before = app.graph.calls().len();
    app.graph.fail(
        GraphMethod::Post,
        &format!("/{IG}/likes"),
        graph_error(613, None),
    );
    comment(&app, IG, Comment::new("c1", "link")).await;
    // Another contact is not held back by this contact's order.
    comment(&app, IG, Comment::new("c2", "link").by("different")).await;
    deliver_paced(&app).await;
    deliver_paced(&app).await;
    let calls = app.graph.calls();
    let targets: Vec<_> = calls[before..]
        .iter()
        .map(|r| {
            let body = r.body.clone().unwrap();
            let target = body
                .get("comment_id")
                .or_else(|| body.pointer("/recipient/comment_id"))
                .cloned()
                .unwrap_or(json!(null));
            (r.path.clone(), target)
        })
        .collect();
    let likes = format!("/{IG}/likes");
    let messages = format!("/{IG}/messages");
    let c1: Vec<_> = targets
        .iter()
        .filter(|(path, target)| *target == json!("c1") || path == "/c1/replies")
        .map(|(path, _)| path.as_str())
        .collect();
    assert_eq!(
        c1,
        [&likes, &likes, "/c1/replies", &messages],
        "{targets:?}"
    );
    let throttled_retry = targets
        .iter()
        .rposition(|(p, t)| *p == likes && *t == json!("c1"));
    let other = targets
        .iter()
        .position(|(p, t)| *p == likes && *t == json!("c2"));
    assert!(other < throttled_retry, "{targets:?}");
}
