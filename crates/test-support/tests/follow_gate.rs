//! The follow gate of the comment-to-dm-link Quick Automation: after the
//! welcome tap, the contact's follow status is asked from Instagram, live,
//! and the link goes to followers; everyone else gets the follow request with
//! an "I'm following" button, until the third request.

use chrono::Duration;
use dmchat_channel_instagram::graph::{GraphError, GraphMethod, GraphRequest};
use dmchat_test_support::{
    TestApp,
    fixtures::{self, Comment},
    graph_error, throttled,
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
    gated_with_public_actions(app, false).await
}

async fn gated_with_public_actions(app: &TestApp, public: bool) -> (Owner, String) {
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
                "toggles": {
                    "welcome_message": true, "ask_to_follow": true,
                    "like_comment": public, "public_reply": public
                },
                "answers": {
                    "public_reply_variants": ["Check your DMs"],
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
    tap_now(app, mid, payload).await;
    settle(app).await;
}

async fn tap_now(app: &TestApp, mid: &str, payload: &str) {
    let item = json!({
        "sender": {"id": fixtures::CONTACT_ID},
        "recipient": {"id": IG},
        "postback": {"mid": mid, "title": "Tap", "payload": payload}
    });
    let delivery = fixtures::delivery(vec![json!({"id": IG, "messaging": [item]})]);
    assert_eq!(app.post_webhook(&delivery).await.status, 200);
    app.drain_jobs().await;
}

async fn settle(app: &TestApp) {
    for _ in 0..2 {
        app.advance(Duration::seconds(5));
        app.drain_jobs().await;
    }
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
    let (owner, welcome) = gated_with_public_actions(&app, true).await;
    follows(&app, true);
    // Like, public reply, private reply, lookup and link fit the default burst.
    tap_now(&app, "tap-1", &welcome).await;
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
async fn lookup_retries_at_the_reported_time_even_when_job_backoff_is_longer(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let (_, welcome) = gated(&app).await;
    for minutes in [90, 1, 1, 1] {
        fails(&app, throttled(613, minutes));
    }
    follows(&app, true);
    tap(&app, "tap-1", &welcome).await;
    // The first wait exceeds the message budget. The fourth is shorter than
    // job backoff. The tap helper has already advanced ten seconds.
    for attempt in 1..=4 {
        app.advance(Duration::seconds(if attempt == 1 {
            90 * 60 - 11
        } else {
            59
        }));
        app.drain_jobs().await;
        assert_eq!(lookups(&app).len(), attempt);
        app.advance(Duration::seconds(1));
        app.drain_jobs().await;
        assert_eq!(lookups(&app).len(), attempt + 1);
    }
    settle(&app).await;
    assert_eq!(text(&sends(&app)[1]), LINK);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_throttled_lookup_cools_down_every_send_then_resumes(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let (owner, welcome) = gated(&app).await;
    fails(
        &app,
        GraphError::Api {
            usage: Default::default(),
            http_status: 500,
            code: 2,
            subcode: None,
            message: String::new(),
        },
    );
    fails(&app, graph_error(4, None));
    follows(&app, true);
    tap(&app, "tap-1", &welcome).await;
    // A 5xx, then an app-wide rate limit: the run waits at the condition.
    assert_eq!(lookups(&app).len(), 2);
    assert_eq!(sends(&app).len(), 1);
    assert_eq!(
        tap_runs(&app, &owner).await,
        [run("running", &["condition"])]
    );
    let taps: Vec<(String,)> = rows(&app, &owner, "SELECT status FROM message_event").await;
    assert_eq!(taps, [("started_run".to_owned(),)]);

    // Another contact comments during the cooldown: their private reply
    // waits for it too.
    let other = Comment::new("other-comment", "link").by("9000000000000002");
    assert_eq!(app.post_webhook(&other.delivery(IG)).await.status, 200);
    app.drain_jobs().await;
    settle(&app).await;
    assert_eq!(sends(&app).len(), 1);

    for _ in 0..12 {
        app.advance(Duration::seconds(10));
        app.drain_jobs().await;
    }
    let sent = sends(&app);
    assert_eq!(sent.len(), 3);
    let texts: Vec<String> = sent[1..].iter().map(text).collect();
    assert!(texts.contains(&LINK.to_owned()), "{texts:?}");
    assert_eq!(lookups(&app).len(), 3);
    assert_eq!(
        tap_runs(&app, &owner).await,
        [run("completed", &["condition", "send_message"])]
    );
}

/// Claims and handles jobs in the background until the held Graph call is in
/// flight, then lets the caller go on while it stays open.
async fn hold_lookup(
    app: &TestApp,
    payload: &str,
) -> (dmchat_test_support::Hold, tokio::task::JoinHandle<()>) {
    hold_lookup_for(app, fixtures::CONTACT_ID, payload).await
}

async fn hold_lookup_for(
    app: &TestApp,
    contact: &str,
    payload: &str,
) -> (dmchat_test_support::Hold, tokio::task::JoinHandle<()>) {
    let hold = app.graph.hold(GraphMethod::Get, &format!("/{contact}"));
    app.advance(Duration::seconds(5));
    let item = json!({
        "sender": {"id": contact},
        "recipient": {"id": IG},
        "postback": {"mid": format!("held-{contact}"), "title": "Tap", "payload": payload}
    });
    let delivery = fixtures::delivery(vec![json!({"id": IG, "messaging": [item]})]);
    assert_eq!(app.post_webhook(&delivery).await.status, 200);
    let ctx = app.worker_context();
    let worker = tokio::spawn(async move {
        while let Some(handled) = dmchat_worker::run_once(&ctx).await.unwrap() {
            assert!(handled.result.is_ok(), "{handled:?}");
        }
    });
    tokio::time::timeout(std::time::Duration::from_secs(5), hold.started())
        .await
        .unwrap();
    (hold, worker)
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_slow_lookup_does_not_hold_back_other_contacts(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let (_owner, welcome) = gated(&app).await;
    follows(&app, true);
    let (hold, worker) = hold_lookup(&app, &welcome).await;

    // While Instagram has not answered, another contact's private reply goes
    // out: the lookup holds no lock and no transaction.
    app.advance(Duration::seconds(5));
    let other = Comment::new("other-comment", "link").by("9000000000000002");
    assert_eq!(app.post_webhook(&other.delivery(IG)).await.status, 200);
    app.drain_jobs().await;
    let sent = sends(&app);
    assert_eq!(sent.len(), 2);
    assert_eq!(
        sent[1].body.as_ref().unwrap()["recipient"],
        json!({"comment_id": "other-comment"})
    );

    hold.release();
    worker.await.unwrap();
    settle(&app).await;
    let sent = sends(&app);
    assert_eq!(sent.len(), 3);
    assert_eq!(text(&sent[2]), LINK);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_lookup_answer_is_dropped_once_the_run_moved_on(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let (owner, welcome) = gated(&app).await;
    follows(&app, true);
    let (hold, worker) = hold_lookup(&app, &welcome).await;
    // The owner deactivates the automation while Instagram is answering.
    let automations: Vec<(Uuid,)> = rows(&app, &owner, "SELECT id FROM automation").await;
    let deactivated = app
        .with_cookie(
            "POST",
            &format!(
                "/api/accounts/{}/automations/{}/deactivate",
                owner.account, automations[0].0
            ),
            &owner.cookie,
        )
        .await;
    assert_eq!(deactivated.status, 200, "{}", deactivated.text());
    hold.release();
    worker.await.unwrap();
    settle(&app).await;
    assert_eq!(sends(&app).len(), 1);
    assert_eq!(lookups(&app).len(), 1);
    let runs: Vec<(String, Option<String>)> = rows(
        &app,
        &owner,
        "SELECT status, cancel_reason FROM run WHERE origin_comment_id IS NULL",
    )
    .await;
    assert_eq!(
        runs,
        [("cancelled".into(), Some("automation_deactivated".into()))]
    );
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_tap_on_an_unreadable_flow_is_settled_as_invalid(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let (owner, welcome) = gated(&app).await;
    // Corrupt the stored version as its owner (versions are immutable).
    let mut tx = app.migrator.begin().await.unwrap();
    for sql in [
        "ALTER TABLE flow_version DISABLE TRIGGER USER",
        "ALTER TABLE flow_version NO FORCE ROW LEVEL SECURITY",
        "UPDATE flow_version SET flow = flow - 'nodes'",
        "ALTER TABLE flow_version FORCE ROW LEVEL SECURITY",
        "ALTER TABLE flow_version ENABLE TRIGGER USER",
    ] {
        sqlx::query(sql).execute(&mut *tx).await.unwrap();
    }
    tx.commit().await.unwrap();
    tap(&app, "tap-1", &welcome).await;
    assert_eq!(sends(&app).len(), 1);
    assert!(lookups(&app).is_empty());
    let taps: Vec<(String, Option<String>)> = rows(
        &app,
        &owner,
        "SELECT status, hold_reason FROM message_event",
    )
    .await;
    assert_eq!(taps, [("recorded".into(), Some("invalid_payload".into()))]);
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

/// Signs the same Instagram account in through another business while the
/// lookup's call is in flight, then lets the old grant's answer arrive.
async fn replace_grant_during_lookup(app: &TestApp, welcome: &str) {
    let (hold, worker) = hold_lookup(app, welcome).await;
    app.sign_in_account("another-portfolio", IG).await;
    hold.release();
    worker.await.unwrap();
    settle(app).await;
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_token_error_of_a_replaced_grant_asks_again_with_the_new_one(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let (owner, welcome) = gated(&app).await;
    fails(&app, graph_error(190, None));
    follows(&app, true);
    replace_grant_during_lookup(&app, &welcome).await;
    // The old grant's 190 neither failed the run nor broke the new grant.
    assert_eq!(lookups(&app).len(), 2);
    let sent = sends(&app);
    assert_eq!(sent.len(), 2);
    assert_eq!(text(&sent[1]), LINK);
    assert_eq!(
        tap_runs(&app, &owner).await,
        [run("completed", &["condition", "send_message"])]
    );
    let accounts = app
        .with_cookie("GET", "/api/accounts", &owner.cookie)
        .await
        .json();
    assert!(
        accounts
            .as_array()
            .unwrap()
            .iter()
            .all(|a| a["disconnected"] == false),
        "{accounts}"
    );
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn an_old_grants_yes_is_not_trusted_after_a_sign_in(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let (owner, welcome) = gated(&app).await;
    follows(&app, true);
    follows(&app, false);
    replace_grant_during_lookup(&app, &welcome).await;
    // The new grant was asked, and its answer decides.
    assert_eq!(lookups(&app).len(), 2);
    let sent = sends(&app);
    assert_eq!(sent.len(), 2);
    assert_eq!(text(&sent[1]), REQUEST);
    assert_eq!(
        tap_runs(&app, &owner).await,
        [run("completed", &["condition", "send_message"])]
    );
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn concurrent_throttled_lookups_both_schedule_their_retry(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let (owner, welcome) = gated(&app).await;
    let second = "9000000000000002";
    let other = Comment::new("other", "link").by(second);
    assert_eq!(app.post_webhook(&other.delivery(IG)).await.status, 200);
    app.drain_jobs().await;
    let other_button = button(&sends(&app)[1]);
    fails(&app, graph_error(613, None));
    let (first, worker) = hold_lookup(&app, &welcome).await;
    let path = format!("/{second}");
    app.graph
        .fail(GraphMethod::Get, &path, graph_error(613, None));
    let (second_call, other_worker) = hold_lookup_for(&app, second, &other_button).await;
    // Let both completions reach the write lock together.
    let mut tx = dmchat_db::account::begin(&app.pool, owner.account)
        .await
        .unwrap();
    sqlx::query("SELECT id FROM channel_account FOR SHARE")
        .execute(&mut *tx)
        .await
        .unwrap();
    first.release();
    second_call.release();
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while sqlx::query_scalar::<_, i64>("SELECT count(*) FROM pg_stat_activity WHERE datname=current_database() AND wait_event_type='Lock'")
            .fetch_one(&app.pool).await.unwrap() < 2 {
            tokio::task::yield_now().await;
        }
    }).await.unwrap();
    tx.commit().await.unwrap();
    worker.await.unwrap();
    other_worker.await.unwrap();
    app.advance(Duration::seconds(29));
    app.drain_jobs().await;
    assert_eq!(lookups(&app).len(), 1);
    assert_eq!(app.graph.calls_to(GraphMethod::Get, &path).len(), 1);
    app.advance(Duration::seconds(1));
    app.drain_jobs().await;
    // The first retry and its message can each use a half-speed slot.
    for _ in 0..2 {
        app.advance(Duration::seconds(10));
        app.drain_jobs().await;
    }
    assert_eq!(lookups(&app).len(), 2);
    assert_eq!(app.graph.calls_to(GraphMethod::Get, &path).len(), 2);
}

/// Stop a worker at the first connection checkout after it spent a Graph
/// slot. A separate worker can then finish a call and commit its pause.
async fn hold_reservation(
    app: &TestApp,
    owner: &Owner,
) -> (
    tokio::sync::watch::Sender<bool>,
    tokio::task::JoinHandle<()>,
) {
    use chrono::{DateTime, Utc};
    use tokio::sync::{Notify, watch};
    let sql = "SELECT next_send_at FROM channel_account";
    let before = rows::<(DateTime<Utc>,)>(app, owner, sql).await[0].0;
    let mut ctx = app.worker_context();
    let reserved = std::sync::Arc::new(Notify::new());
    let signal = reserved.clone();
    let (resume, gate) = watch::channel(false);
    let id = owner.account;
    ctx.pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .before_acquire(move |conn, _| {
            let mut gate = gate.clone();
            let signal = signal.clone();
            Box::pin(async move {
                use sqlx::Connection;
                if !*gate.borrow() {
                    let mut tx = conn.begin().await?;
                    dmchat_db::account::scope(&mut tx, id).await?;
                    let after: DateTime<Utc> = sqlx::query_scalar(sql).fetch_one(&mut *tx).await?;
                    tx.commit().await?;
                    if after != before {
                        signal.notify_one();
                        gate.changed().await.unwrap();
                    }
                }
                Ok(true)
            })
        })
        .connect_with(app.pool.connect_options().as_ref().clone())
        .await
        .unwrap();
    let worker = tokio::spawn(async move {
        while let Some(handled) = dmchat_worker::run_once(&ctx).await.unwrap() {
            assert!(handled.result.is_ok(), "{handled:?}");
        }
    });
    tokio::time::timeout(std::time::Duration::from_secs(5), reserved.notified())
        .await
        .unwrap();
    (resume, worker)
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_reserved_send_observes_a_concurrent_lookup_pause(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let (owner, welcome) = gated(&app).await;
    fails(&app, graph_error(613, None));
    let (lookup, worker) = hold_lookup(&app, &welcome).await;
    let other = Comment::new("other", "link").by("9000000000000002");
    assert_eq!(app.post_webhook(&other.delivery(IG)).await.status, 200);

    let (resume, sender) = hold_reservation(&app, &owner).await;
    lookup.release();
    worker.await.unwrap();
    resume.send(true).unwrap();
    sender.await.unwrap();
    assert_eq!(sends(&app).len(), 1, "the reserved send must wait");
    app.advance(Duration::seconds(30));
    app.drain_jobs().await;
    settle(&app).await;
    assert!(
        sends(&app)
            .iter()
            .any(|s| s.body.as_ref().unwrap()["recipient"]["comment_id"] == "other")
    );
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_reserved_lookup_observes_an_app_pause(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let (owner, welcome) = gated(&app).await;
    follows(&app, true);
    let delivery = fixtures::delivery(vec![json!({"id": IG, "messaging": [{
        "sender": {"id": fixtures::CONTACT_ID}, "recipient": {"id": IG},
        "postback": {"mid": "delayed", "title": "Tap", "payload": welcome}
    }]})]);
    assert_eq!(app.post_webhook(&delivery).await.status, 200);
    let (resume, worker) = hold_reservation(&app, &owner).await;
    let mut conn = app.pool.acquire().await.unwrap();
    dmchat_db::account::slow_app(&mut conn, app.clock_now() + Duration::seconds(30))
        .await
        .unwrap();
    resume.send(true).unwrap();
    worker.await.unwrap();
    assert!(lookups(&app).is_empty());
    app.advance(Duration::seconds(30));
    app.drain_jobs().await;
    assert_eq!(lookups(&app).len(), 1);
    app.advance(Duration::seconds(5));
    app.drain_jobs().await;
    assert_eq!(text(&sends(&app)[1]), LINK);
}
