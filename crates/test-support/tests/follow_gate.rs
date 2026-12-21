//! The follow gate of the comment-to-dm-link Quick Automation: after the
//! welcome tap, the contact's follow status is asked from Instagram, live,
//! and the link goes to followers; everyone else gets the follow request with
//! an "I'm following" button, until the third request.

use chrono::Duration;
use dmchat_channel_instagram::graph::{GraphError, GraphMethod, GraphRequest};
use dmchat_test_support::{
    TestApp,
    fixtures::{self, Comment},
    graph_error,
};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

const IG: &str = "17840000000000001";
const POST: &str = "8000000000000001";
const PROFILE: &str = "/9000000000000001";
const LINK: &str = "Here is the guide 👇";
const REQUEST: &str = "Follow us, then tap below.";

struct Owner {
    cookie: String,
    account: Uuid,
}

/// Signs in, activates a link automation with the welcome message and the
/// follow gate, and has the contact comment. Returns the welcome button's
/// payload.
async fn gated(app: &TestApp) -> (Owner, String) {
    let (cookie, account) = app.sign_in_account("portfolio", IG).await;
    let owner = Owner { cookie, account };
    let uri = format!("/api/accounts/{account}/automations");
    let created = app
        .send_json(
            "POST",
            &uri,
            &owner.cookie,
            &json!({"template_id": "comment-to-dm-link", "language": "en"}),
        )
        .await;
    assert_eq!(created.status, 201, "{}", created.text());
    let draft = created.json();
    assert_eq!(draft["answers"]["follow_button_title"], "I’m following");
    let id = draft["id"].as_str().unwrap();
    let saved = app
        .send_json(
            "PUT",
            &format!("{uri}/{id}"),
            &owner.cookie,
            &json!({
                "toggles": {"welcome_message": true, "ask_to_follow": true},
                "answers": {
                    "post_scope": "specific",
                    "media_id": POST,
                    "keywords": ["link"],
                    "welcome_text": "Welcome!",
                    "welcome_button_title": "Send it",
                    "follow_text": REQUEST,
                    "follow_button_title": "Done",
                    "link_text": LINK,
                    "link_buttons": [{"title": "Read", "url": "https://example.com/guide"}]
                }
            }),
        )
        .await;
    assert_eq!(saved.status, 200, "{}", saved.text());
    let active = app
        .send_json(
            "POST",
            &format!("{uri}/{id}/activate"),
            &owner.cookie,
            &json!({"revision": saved.json()["revision"]}),
        )
        .await;
    assert_eq!(active.status, 200, "{}", active.text());
    let delivery = Comment::new("welcome-comment", "link").delivery(IG);
    assert_eq!(app.post_webhook(&delivery).await.status, 200);
    app.drain_jobs().await;
    let sent = sends(app);
    assert_eq!(sent.len(), 1);
    assert_eq!(text(&sent[0]), "Welcome!");
    // The comment alone never asks Instagram about the contact.
    assert!(lookups(app).is_empty());
    (owner, button(&sent[0]))
}

fn sends(app: &TestApp) -> Vec<GraphRequest> {
    app.graph
        .calls_to(GraphMethod::Post, &format!("/{IG}/messages"))
}

fn lookups(app: &TestApp) -> Vec<GraphRequest> {
    app.graph.calls_to(GraphMethod::Get, PROFILE)
}

fn text(request: &GraphRequest) -> String {
    let message = &request.body.as_ref().unwrap()["message"];
    message["attachment"]["payload"]["text"]
        .as_str()
        .or(message["text"].as_str())
        .unwrap()
        .to_owned()
}

fn button(request: &GraphRequest) -> String {
    request.body.as_ref().unwrap()["message"]["attachment"]["payload"]["buttons"][0]["payload"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn follows(app: &TestApp, yes: bool) {
    app.graph.respond(
        GraphMethod::Get,
        PROFILE,
        json!({"is_user_follow_business": yes, "id": "9000000000000001"}),
    );
}

fn fails(app: &TestApp, error: GraphError) {
    app.graph.fail(GraphMethod::Get, PROFILE, error);
}

async fn tap(app: &TestApp, mid: &str, payload: &str) {
    app.advance(Duration::seconds(5));
    let item = json!({
        "sender": {"id": fixtures::CONTACT_ID},
        "recipient": {"id": IG},
        "postback": {"mid": mid, "title": "Tap", "payload": payload}
    });
    let delivery = fixtures::delivery(vec![json!({"id": IG, "messaging": [item]})]);
    assert_eq!(app.post_webhook(&delivery).await.status, 200);
    app.drain_jobs().await;
}

async fn rows<T>(app: &TestApp, owner: &Owner, sql: &str) -> Vec<T>
where
    T: for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow> + Send + Unpin,
{
    let mut tx = dmchat_db::account::begin(&app.pool, owner.account)
        .await
        .unwrap();
    sqlx::query_as(sql).fetch_all(&mut *tx).await.unwrap()
}

/// Runs after the comment's, oldest first: status, error, steps.
async fn tap_runs(app: &TestApp, owner: &Owner) -> Vec<(String, Option<String>, Vec<String>)> {
    rows(
        app,
        owner,
        "SELECT r.status, r.error,
                array(SELECT s.node_type FROM step_execution s
                       WHERE s.account_id = r.account_id AND s.run_id = r.id ORDER BY s.id)
           FROM run r WHERE r.origin_comment_id IS NULL ORDER BY r.created_at",
    )
    .await
}

fn run(status: &str, steps: &[&str]) -> (String, Option<String>, Vec<String>) {
    (
        status.into(),
        None,
        steps.iter().map(|s| s.to_string()).collect(),
    )
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_follower_gets_the_link_right_after_the_welcome_tap(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let (owner, welcome) = gated(&app).await;
    follows(&app, true);
    tap(&app, "tap-1", &welcome).await;
    let sent = sends(&app);
    assert_eq!(sent.len(), 2);
    assert_eq!(text(&sent[1]), LINK);
    assert_eq!(
        sent[1].body.as_ref().unwrap()["recipient"],
        json!({"id": fixtures::CONTACT_ID})
    );
    let asked = lookups(&app);
    assert_eq!(asked.len(), 1);
    assert_eq!(
        asked[0].query,
        [("fields".to_owned(), "is_user_follow_business".to_owned())]
    );
    assert_eq!(
        tap_runs(&app, &owner).await,
        [run("completed", &["condition", "send_message"])]
    );
    // The tap records the run it started.
    let taps: Vec<(String, bool, Option<String>)> = rows(
        &app,
        &owner,
        "SELECT m.status, m.run_id = r.id, m.hold_reason
           FROM message_event m JOIN run r ON r.origin_comment_id IS NULL",
    )
    .await;
    assert_eq!(taps, [("started_run".into(), true, None)]);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_non_follower_gets_the_request_then_the_link_after_following(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let (owner, welcome) = gated(&app).await;
    follows(&app, false);
    tap(&app, "tap-1", &welcome).await;
    let sent = sends(&app);
    assert_eq!(sent.len(), 2);
    assert_eq!(text(&sent[1]), REQUEST);
    let buttons = &sent[1].body.as_ref().unwrap()["message"]["attachment"]["payload"]["buttons"];
    assert_eq!(buttons.as_array().unwrap().len(), 1);
    assert_eq!(buttons[0]["type"], "postback");
    assert_eq!(buttons[0]["title"], "Done");

    // The contact follows and taps "I'm following": the status is asked
    // again, never cached.
    follows(&app, true);
    tap(&app, "tap-2", &button(&sent[1])).await;
    let sent = sends(&app);
    assert_eq!(sent.len(), 3);
    assert_eq!(text(&sent[2]), LINK);
    assert_eq!(lookups(&app).len(), 2);
    assert_eq!(
        tap_runs(&app, &owner).await,
        [
            run("completed", &["condition", "send_message"]),
            run("completed", &["condition", "send_message"]),
        ]
    );
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_contact_who_never_follows_gets_the_link_after_the_third_request(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let (owner, welcome) = gated(&app).await;
    let mut payload = welcome;
    for request in 1..=3 {
        follows(&app, false);
        tap(&app, &format!("tap-{request}"), &payload).await;
        let sent = sends(&app);
        assert_eq!(sent.len(), 1 + request);
        assert_eq!(text(&sent[request]), REQUEST, "request {request}");
        payload = button(&sent[request]);
    }
    tap(&app, "tap-4", &payload).await;
    let sent = sends(&app);
    assert_eq!(sent.len(), 5);
    assert_eq!(text(&sent[4]), LINK);
    // The fourth visit does not ask: the limit sends the link anyway.
    assert_eq!(lookups(&app).len(), 3);
    let gate = run("completed", &["condition", "send_message"]);
    assert_eq!(
        tap_runs(&app, &owner).await,
        [gate.clone(), gate.clone(), gate.clone(), gate]
    );

    // A new comment starts over: the next tap asks again.
    app.advance(Duration::seconds(5));
    let delivery = Comment::new("another-comment", "link").delivery(IG);
    assert_eq!(app.post_webhook(&delivery).await.status, 200);
    app.drain_jobs().await;
    let welcome = button(&sends(&app)[5]);
    follows(&app, false);
    tap(&app, "tap-5", &welcome).await;
    assert_eq!(text(&sends(&app)[6]), REQUEST);
    assert_eq!(lookups(&app).len(), 4);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_consent_error_routes_to_the_request(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let (owner, welcome) = gated(&app).await;
    fails(&app, graph_error(230, None));
    tap(&app, "tap-1", &welcome).await;
    let sent = sends(&app);
    assert_eq!(sent.len(), 2);
    assert_eq!(text(&sent[1]), REQUEST);
    assert_eq!(
        tap_runs(&app, &owner).await,
        [run("completed", &["condition", "send_message"])]
    );
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_temporary_lookup_failure_retries_the_tap(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let (owner, welcome) = gated(&app).await;
    fails(
        &app,
        GraphError::Api {
            http_status: 500,
            code: 2,
            subcode: None,
            message: String::new(),
        },
    );
    fails(&app, graph_error(4, None));
    follows(&app, true);
    tap(&app, "tap-1", &welcome).await;
    assert_eq!(sends(&app).len(), 1);
    assert!(tap_runs(&app, &owner).await.is_empty());
    let pending: Vec<(String,)> = rows(&app, &owner, "SELECT status FROM message_event").await;
    assert_eq!(pending, [("pending".to_owned(),)]);
    for _ in 0..2 {
        app.advance(Duration::minutes(1));
        app.drain_jobs().await;
    }
    let sent = sends(&app);
    assert_eq!(sent.len(), 2);
    assert_eq!(text(&sent[1]), LINK);
    assert_eq!(lookups(&app).len(), 3);
    assert_eq!(
        tap_runs(&app, &owner).await,
        [run("completed", &["condition", "send_message"])]
    );
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_token_error_fails_the_run_and_asks_to_sign_in_again(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let (owner, welcome) = gated(&app).await;
    fails(&app, graph_error(190, None));
    tap(&app, "tap-1", &welcome).await;
    assert_eq!(sends(&app).len(), 1);
    assert_eq!(
        tap_runs(&app, &owner).await,
        [(
            "failed".into(),
            Some("Instagram access lost: sign in again".into()),
            vec!["condition".into()]
        )]
    );
    let accounts = app
        .with_cookie("GET", "/api/accounts", &owner.cookie)
        .await
        .json();
    let account = accounts
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == json!(owner.account))
        .cloned()
        .unwrap_or(Value::Null);
    // The Account shows the sign-in-again banner.
    assert_eq!(account["disconnected"], true, "{accounts}");
}
