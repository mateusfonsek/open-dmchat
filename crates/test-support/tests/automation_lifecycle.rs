//! The automation lifecycle: edit an active automation (draft), publish,
//! deactivate, reactivate and delete.

use chrono::Duration;
use dmchat_channel_instagram::graph::{GraphMethod, GraphRequest};
use dmchat_db::run::{self, NewRun};
use dmchat_jobs::kind;
use dmchat_test_support::{TestApp, TestResponse, fixtures::Comment};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

const IG: &str = "17840000000000001";
const OTHER_IG: &str = "17840000000000002";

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

fn answers(keyword: &str, url: &str) -> Value {
    json!({
        "post_scope": "any",
        "media_id": null,
        "keywords": [keyword],
        "exclude_keywords": [],
        "include_replies": false,
        "link_text": "Here is the guide",
        "link_buttons": [{"title": "Open", "url": url}]
    })
}

async fn save(app: &TestApp, owner: &Owner, id: &str, answers: &Value) -> Value {
    let saved = app
        .send_json(
            "PUT",
            &owner.uri(&format!("/automations/{id}")),
            &owner.cookie,
            &json!({"toggles": {}, "answers": answers}),
        )
        .await;
    assert_eq!(saved.status, 200, "{}", saved.text());
    saved.json()
}

async fn try_publish(app: &TestApp, owner: &Owner, id: &str, revision: &Value) -> TestResponse {
    app.send_json(
        "POST",
        &owner.uri(&format!("/automations/{id}/activate")),
        &owner.cookie,
        &json!({ "revision": revision }),
    )
    .await
}

async fn publish(app: &TestApp, owner: &Owner, id: &str, revision: &Value) -> Value {
    let published = try_publish(app, owner, id, revision).await;
    assert_eq!(published.status, 200, "{}", published.text());
    published.json()
}

/// Creates, saves and activates an automation answering `keyword` with `url`.
async fn live_automation(app: &TestApp, owner: &Owner, keyword: &str, url: &str) -> String {
    let created = app
        .send_json(
            "POST",
            &owner.uri("/automations"),
            &owner.cookie,
            &json!({"template_id": "comment-to-dm-link", "language": "en"}),
        )
        .await;
    assert_eq!(created.status, 201, "{}", created.text());
    let id = created.json()["id"].as_str().unwrap().to_owned();
    let saved = save(app, owner, &id, &answers(keyword, url)).await;
    let active = publish(app, owner, &id, &saved["revision"]).await;
    assert_eq!(active["status"], "active");
    id
}

async fn lifecycle(app: &TestApp, owner: &Owner, id: &str, action: &str) -> TestResponse {
    let uri = owner.uri(&format!("/automations/{id}"));
    match action {
        "delete" => app.with_cookie("DELETE", &uri, &owner.cookie).await,
        _ => {
            app.with_cookie("POST", &format!("{uri}/{action}"), &owner.cookie)
                .await
        }
    }
}

async fn detail(app: &TestApp, owner: &Owner, id: &str) -> TestResponse {
    app.with_cookie(
        "GET",
        &owner.uri(&format!("/automations/{id}")),
        &owner.cookie,
    )
    .await
}

/// Delivers a comment and runs the worker to completion.
async fn comment(app: &TestApp, ig: &str, comment: Comment) {
    assert_eq!(app.post_webhook(&comment.delivery(ig)).await.status, 200);
    settle(app).await;
}

/// Runs the worker to completion, letting paced sends (one per send
/// interval per Instagram account) go out.
async fn settle(app: &TestApp) {
    app.drain_jobs().await;
    app.advance(dmchat_worker::config::DEFAULT_SEND_INTERVAL);
    app.drain_jobs().await;
}

/// Delivers a comment and runs the worker only until the comment is routed:
/// the run has started and its messages wait in the outbox.
async fn comment_with_sends_queued(app: &TestApp, ig: &str, comment: Comment) {
    assert_eq!(app.post_webhook(&comment.delivery(ig)).await.status, 200);
    let ctx = app.worker_context();
    loop {
        let handled = dmchat_worker::run_once(&ctx)
            .await
            .unwrap()
            .expect("the comment is routed before the queue drains");
        assert!(handled.result.is_ok(), "{handled:?}");
        if handled.job.kind == kind::PROCESS_COMMENT {
            return;
        }
    }
}

fn sends(app: &TestApp, ig: &str) -> Vec<GraphRequest> {
    app.graph
        .calls_to(GraphMethod::Post, &format!("/{ig}/messages"))
}

fn sent_text(request: &GraphRequest) -> String {
    request.body.as_ref().unwrap().to_string()
}

/// `(status, cancel_reason)` of the automation's runs, sorted.
async fn runs(app: &TestApp, owner: &Owner, id: &str) -> Vec<(String, Option<String>)> {
    let mut tx = dmchat_db::account::begin(&app.pool, owner.account)
        .await
        .unwrap();
    let rows = sqlx::query_as(
        "SELECT status, cancel_reason FROM run WHERE automation_id = $1 ORDER BY 1, 2",
    )
    .bind(Uuid::parse_str(id).unwrap())
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    rows
}

/// `(status, error_reason)` of the Account's outbound messages, sorted.
async fn outbox(app: &TestApp, owner: &Owner) -> Vec<(String, Option<String>)> {
    let mut tx = dmchat_db::account::begin(&app.pool, owner.account)
        .await
        .unwrap();
    let rows = sqlx::query_as("SELECT status, error_reason FROM outbound_message ORDER BY 1, 2")
        .fetch_all(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    rows
}

/// Puts a synthetic run of the automation in the "waiting for an answer"
/// state, as a question would (Release 0's template has none yet).
async fn waiting_run(app: &TestApp, owner: &Owner, id: &str) {
    let mut tx = dmchat_db::account::begin(&app.pool, owner.account)
        .await
        .unwrap();
    let (flow_version_id, contact_id): (Uuid, Uuid) = sqlx::query_as(
        "SELECT a.live_flow_version_id, c.id FROM automation a, contact c
          WHERE a.id = $1 ORDER BY c.created_at LIMIT 1",
    )
    .bind(Uuid::parse_str(id).unwrap())
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    run::insert(
        &mut tx,
        owner.account,
        NewRun {
            automation_id: Uuid::parse_str(id).unwrap(),
            flow_version_id,
            contact_id,
            status: "waiting_question",
            current_node_id: None,
            origin_comment_id: None,
            error: None,
            visits: None,
        },
        false,
        app.clock_now(),
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn editing_an_active_automation_changes_nothing_until_it_is_published(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    let id = live_automation(&app, &owner, "link", "https://example.com/old").await;

    let draft = save(
        &app,
        &owner,
        &id,
        &answers("guide", "https://example.com/new"),
    )
    .await;
    assert_eq!(draft["status"], "active");
    assert_eq!(draft["has_unpublished_changes"], true);
    assert_eq!(draft["live_version"], 1);
    comment(&app, IG, Comment::new("18000000000000001", "guide")).await;
    comment(&app, IG, Comment::new("18000000000000002", "link")).await;
    let sent = sends(&app, IG);
    assert_eq!(sent.len(), 1);
    assert!(sent_text(&sent[0]).contains("https://example.com/old"));

    let published = publish(&app, &owner, &id, &draft["revision"]).await;
    assert_eq!(published["live_version"], 2);
    assert_eq!(published["has_unpublished_changes"], false);
    comment(&app, IG, Comment::new("18000000000000003", "link")).await;
    comment(&app, IG, Comment::new("18000000000000004", "guide")).await;
    let sent = sends(&app, IG);
    assert_eq!(sent.len(), 2);
    assert!(sent_text(&sent[1]).contains("https://example.com/new"));
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_run_started_before_a_publish_completes_on_its_original_version(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    let id = live_automation(&app, &owner, "link", "https://example.com/old").await;

    // The run starts; its private reply is still waiting to be sent...
    comment_with_sends_queued(&app, IG, Comment::new("18000000000000001", "link")).await;
    assert!(sends(&app, IG).is_empty());
    // ...when a new version is published.
    let draft = save(
        &app,
        &owner,
        &id,
        &answers("link", "https://example.com/new"),
    )
    .await;
    publish(&app, &owner, &id, &draft["revision"]).await;
    settle(&app).await;

    let sent = sends(&app, IG);
    assert_eq!(sent.len(), 1);
    assert!(sent_text(&sent[0]).contains("https://example.com/old"));
    comment(&app, IG, Comment::new("18000000000000002", "link")).await;
    let sent = sends(&app, IG);
    assert_eq!(sent.len(), 2);
    assert!(sent_text(&sent[1]).contains("https://example.com/new"));
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_deactivated_automation_ignores_matching_comments_until_reactivated(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    let id = live_automation(&app, &owner, "link", "https://example.com/guide").await;
    // One run waits for an answer; another's private reply is still queued.
    comment(&app, IG, Comment::new("18000000000000001", "link")).await;
    assert_eq!(sends(&app, IG).len(), 1);
    waiting_run(&app, &owner, &id).await;
    comment_with_sends_queued(
        &app,
        IG,
        Comment::new("18000000000000002", "link").by("100000000000002"),
    )
    .await;

    let inactive = lifecycle(&app, &owner, &id, "deactivate").await;
    assert_eq!(inactive.status, 200, "{}", inactive.text());
    assert_eq!(inactive.json()["status"], "inactive");
    assert_eq!(inactive.json()["live_version"], 1);
    settle(&app).await;
    assert_eq!(
        sends(&app, IG).len(),
        1,
        "nothing is sent after deactivating"
    );
    assert_eq!(
        runs(&app, &owner, &id).await,
        [
            ("cancelled".into(), Some("automation_deactivated".into())),
            ("completed".into(), None),
            ("completed".into(), None),
        ]
    );
    assert_eq!(
        outbox(&app, &owner).await,
        [
            ("failed".into(), Some("automation_deactivated".into())),
            ("sent".into(), None),
        ]
    );

    comment(&app, IG, Comment::new("18000000000000003", "link")).await;
    assert_eq!(sends(&app, IG).len(), 1);
    assert_eq!(lifecycle(&app, &owner, &id, "deactivate").await.status, 409);

    let active = lifecycle(&app, &owner, &id, "reactivate").await;
    assert_eq!(active.status, 200, "{}", active.text());
    assert_eq!(active.json()["status"], "active");
    assert_eq!(lifecycle(&app, &owner, &id, "reactivate").await.status, 409);
    comment(&app, IG, Comment::new("18000000000000004", "link")).await;
    let sent = sends(&app, IG);
    assert_eq!(sent.len(), 2);
    assert_eq!(
        sent[1].body.as_ref().unwrap()["recipient"]["comment_id"],
        "18000000000000004"
    );
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn reactivating_restores_the_live_version_not_the_draft(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    let id = live_automation(&app, &owner, "link", "https://example.com/live").await;
    assert_eq!(lifecycle(&app, &owner, &id, "deactivate").await.status, 200);
    let draft = save(
        &app,
        &owner,
        &id,
        &answers("guide", "https://example.com/draft"),
    )
    .await;
    assert_eq!(draft["status"], "inactive");
    assert_eq!(draft["has_unpublished_changes"], true);

    let active = lifecycle(&app, &owner, &id, "reactivate").await.json();
    assert_eq!(active["has_unpublished_changes"], true);
    comment(&app, IG, Comment::new("18000000000000001", "guide")).await;
    comment(&app, IG, Comment::new("18000000000000002", "link")).await;
    let sent = sends(&app, IG);
    assert_eq!(sent.len(), 1);
    assert!(sent_text(&sent[0]).contains("https://example.com/live"));
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_deleted_automation_disappears_and_sends_nothing_more(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    let id = live_automation(&app, &owner, "link", "https://example.com/guide").await;
    let kept = live_automation(&app, &owner, "shop", "https://example.com/shop").await;
    // A second publish: the automation has two flow versions.
    let draft = save(
        &app,
        &owner,
        &id,
        &answers("link", "https://example.com/v2"),
    )
    .await;
    publish(&app, &owner, &id, &draft["revision"]).await;
    comment(&app, IG, Comment::new("18000000000000001", "link")).await;
    waiting_run(&app, &owner, &id).await;
    comment_with_sends_queued(
        &app,
        IG,
        Comment::new("18000000000000002", "link").by("100000000000002"),
    )
    .await;
    assert_eq!(sends(&app, IG).len(), 1);

    let deleted = lifecycle(&app, &owner, &id, "delete").await;
    assert_eq!(deleted.status, 204, "{}", deleted.text());
    settle(&app).await;
    assert_eq!(sends(&app, IG).len(), 1, "nothing is sent after deleting");
    assert_eq!(detail(&app, &owner, &id).await.status, 404);
    let listed = app
        .with_cookie("GET", &owner.uri("/automations"), &owner.cookie)
        .await
        .json();
    let ids: Vec<&str> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, [kept.as_str()]);
    assert_eq!(lifecycle(&app, &owner, &id, "delete").await.status, 404);
    assert_eq!(lifecycle(&app, &owner, &id, "reactivate").await.status, 404);

    // Nothing of it is left; the comments stay recorded, without a run.
    let mut tx = dmchat_db::account::begin(&app.pool, owner.account)
        .await
        .unwrap();
    let automation_id = Uuid::parse_str(&id).unwrap();
    for table in ["run", "flow_version", "trigger"] {
        let left: i64 = sqlx::query_scalar(&format!(
            "SELECT count(*) FROM {table} WHERE automation_id = $1"
        ))
        .bind(automation_id)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
        assert_eq!(left, 0, "{table}");
    }
    let (outbound, steps, comments, comment_runs): (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM outbound_message), (SELECT count(*) FROM step_execution),
                (SELECT count(*) FROM comment_event), (SELECT count(run_id) FROM comment_event)",
    )
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    assert_eq!((outbound, steps, comments, comment_runs), (0, 0, 2, 0));

    // Its keyword no longer triggers anything; the other automation still works.
    comment(&app, IG, Comment::new("18000000000000003", "link")).await;
    assert_eq!(sends(&app, IG).len(), 1);
    comment(&app, IG, Comment::new("18000000000000004", "shop")).await;
    assert_eq!(sends(&app, IG).len(), 2);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn drafts_cannot_be_deactivated_but_can_be_deleted(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    let created = app
        .send_json(
            "POST",
            &owner.uri("/automations"),
            &owner.cookie,
            &json!({"template_id": "comment-to-dm-link", "language": "en"}),
        )
        .await
        .json();
    let id = created["id"].as_str().unwrap();
    assert_eq!(lifecycle(&app, &owner, id, "deactivate").await.status, 409);
    assert_eq!(lifecycle(&app, &owner, id, "reactivate").await.status, 409);
    assert_eq!(lifecycle(&app, &owner, id, "delete").await.status, 204);
    assert_eq!(detail(&app, &owner, id).await.status, 404);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_run_cannot_start_for_an_automation_that_is_no_longer_active(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    let id = live_automation(&app, &owner, "link", "https://example.com/guide").await;
    comment(&app, IG, Comment::new("18000000000000001", "link")).await;
    assert_eq!(lifecycle(&app, &owner, &id, "deactivate").await.status, 200);

    // Routing that read the live triggers before the deactivation committed
    // cannot start a run afterwards.
    let mut tx = dmchat_db::account::begin(&app.pool, owner.account)
        .await
        .unwrap();
    let (flow_version_id, contact_id): (Uuid, Uuid) = sqlx::query_as(
        "SELECT a.live_flow_version_id, c.id FROM automation a, contact c WHERE a.id = $1",
    )
    .bind(Uuid::parse_str(&id).unwrap())
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    let started = run::insert(
        &mut tx,
        owner.account,
        NewRun {
            automation_id: Uuid::parse_str(&id).unwrap(),
            flow_version_id,
            contact_id,
            status: "running",
            current_node_id: None,
            origin_comment_id: None,
            error: None,
            visits: None,
        },
        false,
        app.clock_now(),
    )
    .await;
    assert!(started.is_err(), "{started:?}");
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn account_a_cannot_deactivate_reactivate_or_delete_account_bs_automation(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let a = owner(&app, "business-a", IG).await;
    let b = owner(&app, "business-b", OTHER_IG).await;
    let b_automation = live_automation(&app, &b, "link", "https://example.com/guide").await;

    for action in ["deactivate", "reactivate", "delete"] {
        // Under B's Account with A's session, and under A's own Account.
        let path = format!("/automations/{b_automation}");
        let foreign = format!("/api/accounts/{}{path}", b.account);
        let response = match action {
            "delete" => app.with_cookie("DELETE", &foreign, &a.cookie).await,
            _ => {
                app.with_cookie("POST", &format!("{foreign}/{action}"), &a.cookie)
                    .await
            }
        };
        assert_eq!(response.status, 404, "{action} under B's Account");
        assert_eq!(
            lifecycle(&app, &a, &b_automation, action).await.status,
            404,
            "{action} under A's Account"
        );
    }
    let still = detail(&app, &b, &b_automation).await.json();
    assert_eq!(still["status"], "active");
    comment(&app, OTHER_IG, Comment::new("18000000000000001", "link")).await;
    assert_eq!(sends(&app, OTHER_IG).len(), 1);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_publish_prepared_before_a_deactivation_cannot_reactivate(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    let id = live_automation(&app, &owner, "link", "https://example.com/old").await;

    // Tab A saves for a publish; tab B deactivates; A's publish arrives late.
    let saved = save(
        &app,
        &owner,
        &id,
        &answers("link", "https://example.com/new"),
    )
    .await;
    assert_eq!(lifecycle(&app, &owner, &id, "deactivate").await.status, 200);
    assert_eq!(
        try_publish(&app, &owner, &id, &saved["revision"])
            .await
            .status,
        409
    );

    // Tab A's save itself arrives after the deactivation.
    let late = save(
        &app,
        &owner,
        &id,
        &answers("link", "https://example.com/new"),
    )
    .await;
    assert_eq!(late["status"], "inactive");
    assert_eq!(
        try_publish(&app, &owner, &id, &late["revision"])
            .await
            .status,
        409
    );

    assert_eq!(detail(&app, &owner, &id).await.json()["status"], "inactive");
    comment(&app, IG, Comment::new("18000000000000001", "link")).await;
    assert!(sends(&app, IG).is_empty());

    // A revision saved before a reactivation is stale too.
    assert_eq!(lifecycle(&app, &owner, &id, "reactivate").await.status, 200);
    assert_eq!(
        try_publish(&app, &owner, &id, &late["revision"])
            .await
            .status,
        409
    );
    let current = detail(&app, &owner, &id).await.json();
    let published = publish(&app, &owner, &id, &current["revision"]).await;
    assert_eq!(published["live_version"], 2);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn the_list_shows_the_published_post_scope_not_the_drafts(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    let id = live_automation(&app, &owner, "link", "https://example.com/guide").await;
    let created = detail(&app, &owner, &id).await.json();
    assert_eq!(created["live_post_scope"], "any");
    assert_eq!(created["live_media_id"], Value::Null);

    let mut specific = answers("link", "https://example.com/guide");
    specific["post_scope"] = json!("specific");
    specific["media_id"] = json!("8000000000000001");
    let saved = save(&app, &owner, &id, &specific).await;
    // Saved, not published: what matches is still any post.
    assert_eq!(saved["answers"]["post_scope"], "specific");
    assert_eq!(saved["live_post_scope"], "any");
    publish(&app, &owner, &id, &saved["revision"]).await;
    let listed = app
        .with_cookie("GET", &owner.uri("/automations"), &owner.cookie)
        .await
        .json();
    assert_eq!(listed[0]["live_post_scope"], "specific");
    assert_eq!(listed[0]["live_media_id"], "8000000000000001");
}

async fn is_ours(app: &TestApp, account: Uuid, mid: &str) -> bool {
    let mut tx = dmchat_db::account::begin(&app.pool, account).await.unwrap();
    let ours = dmchat_db::run::is_our_send(&mut tx, account, mid)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    ours
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn sent_message_ids_outlive_a_deleted_automation_for_30_days(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    let other = owner_of(&app, "other", OTHER_IG).await;
    let id = live_automation(&app, &owner, "link", "https://example.com/guide").await;
    app.graph.respond(
        GraphMethod::Post,
        &format!("/{IG}/messages"),
        json!({"recipient_id": "100000000000001", "message_id": "synthetic-mid-1"}),
    );
    comment(&app, IG, Comment::new("18000000000000001", "link")).await;
    assert_eq!(sends(&app, IG).len(), 1);

    assert_eq!(lifecycle(&app, &owner, &id, "delete").await.status, 204);
    assert!(is_ours(&app, owner.account, "synthetic-mid-1").await);
    assert!(!is_ours(&app, owner.account, "synthetic-mid-2").await);
    // Another Account never sees it.
    assert!(!is_ours(&app, other, "synthetic-mid-1").await);

    // Its echo, delivered after the delete, is still DMChat's own message,
    // not a human reply: the contact is not paused.
    let echo = dmchat_test_support::fixtures::echo(
        IG,
        dmchat_test_support::fixtures::CONTACT_ID,
        "synthetic-mid-1",
        "Here is the guide",
    );
    assert_eq!(app.post_webhook(&echo).await.status, 200);
    settle(&app).await;
    let mut tx = dmchat_db::account::begin(&app.pool, owner.account)
        .await
        .unwrap();
    let paused: Vec<Option<chrono::DateTime<chrono::Utc>>> =
        sqlx::query_scalar("SELECT paused_until FROM contact")
            .fetch_all(&mut *tx)
            .await
            .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(paused, [None]);

    // Purged with the raw events after 30 days.
    app.advance(Duration::days(30) + Duration::hours(1));
    let handled = app.drain_jobs().await;
    assert!(handled.iter().any(|h| h.job.kind == kind::PURGE));
    assert!(!is_ours(&app, owner.account, "synthetic-mid-1").await);
}

async fn owner_of(app: &TestApp, business: &str, ig: &str) -> Uuid {
    app.sign_in_account(business, ig).await.1
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_comment_routed_to_an_automation_being_deleted_goes_to_the_remaining_triggers(
    pool: PgPool,
) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    let any_post = live_automation(&app, &owner, "link", "https://example.com/any").await;
    // The newer, more specific automation, which routing prefers.
    app.advance(Duration::minutes(1));
    let specific = {
        let created = app
            .send_json(
                "POST",
                &owner.uri("/automations"),
                &owner.cookie,
                &json!({"template_id": "comment-to-dm-link", "language": "en"}),
            )
            .await
            .json();
        let id = created["id"].as_str().unwrap().to_owned();
        let mut on_post = answers("link", "https://example.com/specific");
        on_post["post_scope"] = json!("specific");
        on_post["media_id"] = json!("8000000000000001");
        let saved = save(&app, &owner, &id, &on_post).await;
        publish(&app, &owner, &id, &saved["revision"]).await;
        id
    };

    settle(&app).await;
    // The deletion is under way (uncommitted) when the comment is routed.
    let mut deleting = dmchat_db::account::begin(&app.pool, owner.account)
        .await
        .unwrap();
    let specific_id = Uuid::parse_str(&specific).unwrap();
    dmchat_db::automation::find_for_update(&mut deleting, owner.account, specific_id)
        .await
        .unwrap()
        .unwrap();
    dmchat_db::automation::delete(&mut deleting, owner.account, specific_id, app.clock_now())
        .await
        .unwrap();

    let comment = Comment::new("18000000000000001", "link").on("8000000000000001");
    assert_eq!(app.post_webhook(&comment.delivery(IG)).await.status, 200);
    let ctx = app.worker_context();
    let ingested = dmchat_worker::run_once(&ctx).await.unwrap().unwrap();
    assert_eq!(ingested.job.kind, kind::PROCESS_RAW_EVENT);
    let routing = tokio::spawn(async move { dmchat_worker::run_once(&ctx).await });
    // Routing has read both triggers, picked the specific one and waits for
    // the deletion to finish.
    loop {
        let waiting: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM pg_stat_activity WHERE wait_event_type = 'Lock'",
        )
        .fetch_one(&app.pool)
        .await
        .unwrap();
        if routing.is_finished() {
            panic!("routing did not wait for the deletion");
        }
        if waiting > 0 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    deleting.commit().await.unwrap();
    let routed = routing.await.unwrap().unwrap().unwrap();
    assert_eq!(routed.job.kind, kind::PROCESS_COMMENT);
    assert!(routed.result.is_ok(), "{routed:?}");
    settle(&app).await;

    let sent = sends(&app, IG);
    assert_eq!(sent.len(), 1);
    assert!(sent_text(&sent[0]).contains("https://example.com/any"));
    assert_eq!(runs(&app, &owner, &any_post).await.len(), 1);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn deactivating_withdraws_a_reserved_send(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    let id = live_automation(&app, &owner, "link", "https://example.com/guide").await;
    comment_with_sends_queued(&app, IG, Comment::new("18000000000000001", "link")).await;
    // The private reply is reserved for sending (its request not started).
    let mut tx = dmchat_db::account::begin(&app.pool, owner.account)
        .await
        .unwrap();
    sqlx::query("UPDATE outbound_message SET status = 'sending'")
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();

    assert_eq!(lifecycle(&app, &owner, &id, "deactivate").await.status, 200);
    assert_eq!(
        outbox(&app, &owner).await,
        [("failed".into(), Some("automation_deactivated".into()))]
    );
    settle(&app).await;
    assert!(sends(&app, IG).is_empty());
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn concurrent_saves_and_publishes_preserve_revision_and_lifecycle(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "business", IG).await;
    let id = live_automation(&app, &owner, "old", "https://example.com").await;
    let edit = |words| answers(words, "https://example.com/new");
    let (one, two) = (edit("one"), edit("two"));
    let (a, b) = tokio::join!(save(&app, &owner, &id, &one), save(&app, &owner, &id, &two));
    let (first, last) = if a["revision"] == 2 { (a, b) } else { (b, a) };
    assert_eq!(first["revision"], 2);
    assert_eq!(last["revision"], 3);
    assert_eq!(detail(&app, &owner, &id).await.json(), last);
    let activate = |revision| try_publish(&app, &owner, &id, revision);
    assert_eq!(activate(&first["revision"]).await.status, 409);
    let retry = || activate(&last["revision"]);
    let (a, b, c, d, e) = tokio::join!(retry(), retry(), retry(), retry(), retry());
    for response in [a, b, c, d, e, retry().await] {
        assert_eq!(response.status, 200);
        assert_eq!(response.json()["live_version"], 2);
    }
    assert_eq!(activate(&first["revision"]).await.status, 409);

    let winner = last["answers"]["keywords"][0].as_str().unwrap();
    comment(&app, IG, Comment::new("published", winner)).await;
    assert_eq!(sends(&app, IG).len(), 1);
    assert!(sent_text(&sends(&app, IG)[0]).contains("https://example.com/new"));
    app.advance(Duration::minutes(1));
    assert_eq!(retry().await.json()["live_version"], 2);

    for action in ["deactivate", "delete"] {
        let saved = save(&app, &owner, &id, &edit(action)).await;
        let (published, stopped) = tokio::join!(
            try_publish(&app, &owner, &id, &saved["revision"]),
            lifecycle(&app, &owner, &id, action)
        );
        let after = detail(&app, &owner, &id).await;
        // Both legal serial orders must leave every possible trigger silent.
        let all = "one two deactivate delete";
        let before = sends(&app, IG).len();
        comment(&app, IG, Comment::new(action, all)).await;
        assert_eq!(sends(&app, IG).len(), before);
        if action == "deactivate" {
            assert!(matches!(published.status.as_u16(), 200 | 409));
            assert_eq!(stopped.status, 200);
            assert_eq!(after.json()["status"], "inactive");
            assert_eq!(lifecycle(&app, &owner, &id, "reactivate").await.status, 200);
            let live = if published.status == 200 {
                action
            } else {
                winner
            };
            comment(&app, IG, Comment::new("restored", live)).await;
            assert_eq!(sends(&app, IG).len(), before + 1);
        } else {
            assert!(matches!(published.status.as_u16(), 200 | 404));
            assert_eq!(stopped.status, 204);
            assert_eq!(after.status, 404);
        }
    }
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn deactivation_during_http_preserves_success_and_cancels_retry(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    let id = live_automation(&app, &owner, "link", "https://example.com/guide").await;
    let path = format!("/{IG}/messages");
    let mut requests = Vec::new();
    for contact in ["first", "second"] {
        comment_with_sends_queued(&app, IG, Comment::new(contact, "link").by(contact)).await;
        let hold = app.graph.hold(GraphMethod::Post, &path);
        let ctx = app.worker_context();
        let worker =
            tokio::spawn(async move { dmchat_worker::run_once(&ctx).await.unwrap().unwrap() });
        tokio::time::timeout(std::time::Duration::from_secs(5), hold.started())
            .await
            .unwrap();
        requests.push((hold, worker));
    }
    // Neither the channel account nor the outbox is locked during HTTP.
    let response = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        lifecycle(&app, &owner, &id, "deactivate"),
    )
    .await
    .unwrap();
    assert_eq!(response.status, 200);
    app.graph
        .respond(GraphMethod::Post, &path, json!({"message_id": "delivered"}))
        .fail(
            GraphMethod::Post,
            &path,
            dmchat_test_support::graph_error(613, None),
        );
    for (hold, worker) in requests {
        hold.release();
        let handled = worker.await.unwrap();
        assert!(handled.result.is_ok(), "{handled:?}");
    }
    app.advance(Duration::minutes(2));
    app.drain_jobs().await;
    assert_eq!(sends(&app, IG).len(), 2);
    assert_eq!(
        outbox(&app, &owner).await,
        [
            ("failed".into(), Some("automation_deactivated".into())),
            ("sent".into(), None)
        ]
    );
}

/// Runs the next job on its own worker until its Graph send is in flight.
async fn hold_send(
    app: &TestApp,
) -> (
    dmchat_test_support::Hold,
    tokio::task::JoinHandle<dmchat_worker::Handled>,
) {
    let hold = app
        .graph
        .hold(GraphMethod::Post, &format!("/{IG}/messages"));
    let ctx = app.worker_context();
    let worker = tokio::spawn(async move { dmchat_worker::run_once(&ctx).await.unwrap().unwrap() });
    tokio::time::timeout(std::time::Duration::from_secs(5), hold.started())
        .await
        .expect("the send is in flight");
    (hold, worker)
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_throttled_send_waits_for_the_channel_account_without_its_message_locked(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    let id = live_automation(&app, &owner, "link", "https://example.com/guide").await;
    comment_with_sends_queued(&app, IG, Comment::new("first", "link")).await;
    let (hold, worker) = hold_send(&app).await;
    app.graph.fail(
        GraphMethod::Post,
        &format!("/{IG}/messages"),
        dmchat_test_support::graph_error(613, None),
    );
    // Like a lookup being completed: it holds the channel account and may
    // go on to wait for the automation.
    let mut lookup = dmchat_db::account::begin(&app.pool, owner.account)
        .await
        .unwrap();
    dmchat_db::account::credentials(&mut lookup, owner.account)
        .await
        .unwrap();
    hold.release();
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM pg_stat_activity
              WHERE datname = current_database() AND wait_event_type = 'Lock'",
        )
        .fetch_one(&app.pool)
        .await
        .unwrap()
            == 0
        {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the throttled send waits for the channel account");
    // A deactivation holds the automation and needs the message: it must not
    // wait for the send, or the three would deadlock.
    let response = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        lifecycle(&app, &owner, &id, "deactivate"),
    )
    .await
    .expect("the message is not locked");
    assert_eq!(response.status, 200);
    lookup.commit().await.unwrap();
    let handled = worker.await.unwrap();
    assert!(handled.result.is_ok(), "{handled:?}");
    app.advance(Duration::minutes(2));
    app.drain_jobs().await;
    assert_eq!(sends(&app, IG).len(), 1);
    assert_eq!(
        outbox(&app, &owner).await,
        [("failed".into(), Some("automation_deactivated".into()))]
    );
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn the_echo_of_a_send_in_flight_while_its_automation_is_deleted_is_ours(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    let id = live_automation(&app, &owner, "link", "https://example.com/guide").await;
    comment_with_sends_queued(&app, IG, Comment::new("first", "link")).await;
    let (hold, worker) = hold_send(&app).await;
    app.graph.respond(
        GraphMethod::Post,
        &format!("/{IG}/messages"),
        json!({"message_id": "delivered"}),
    );
    let deleted = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        lifecycle(&app, &owner, &id, "delete"),
    )
    .await
    .expect("the delete does not wait for Instagram");
    assert_eq!(deleted.status, 204);
    // The echo arrives before the send's answer is recorded.
    let echo = dmchat_test_support::fixtures::echo(
        IG,
        dmchat_test_support::fixtures::CONTACT_ID,
        "delivered",
        "Here is the guide",
    );
    assert_eq!(app.post_webhook(&echo).await.status, 200);
    app.drain_jobs().await;
    hold.release();
    let handled = worker.await.unwrap();
    assert!(handled.result.is_ok(), "{handled:?}");
    app.advance(Duration::seconds(5));
    app.drain_jobs().await;
    let mut tx = dmchat_db::account::begin(&app.pool, owner.account)
        .await
        .unwrap();
    let events: Vec<(String,)> = sqlx::query_as("SELECT status FROM message_event")
        .fetch_all(&mut *tx)
        .await
        .unwrap();
    assert_eq!(events, [("recorded".into(),)]);
}

async fn rename(app: &TestApp, owner: &Owner, id: &str, name: &Value) -> TestResponse {
    app.send_json(
        "PATCH",
        &owner.uri(&format!("/automations/{id}")),
        &owner.cookie,
        &json!({ "name": name }),
    )
    .await
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn renaming_is_independent_of_the_form_and_of_what_is_live(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;

    // A draft whose form was never completed can already be named.
    let created = app
        .send_json(
            "POST",
            &owner.uri("/automations"),
            &owner.cookie,
            &json!({"template_id": "comment-to-dm-link", "language": "en"}),
        )
        .await
        .json();
    assert_eq!(created["name"], Value::Null);
    let draft = created["id"].as_str().unwrap();
    let named = rename(&app, &owner, draft, &json!("  Travel guide ")).await;
    assert_eq!(named.status, 200, "{}", named.text());
    assert_eq!(named.json()["name"], "Travel guide");
    assert_eq!(named.json()["draft_saved"], false);

    // On a live automation it is not a change to publish, and a publish
    // prepared before the rename still goes through.
    let id = live_automation(&app, &owner, "link", "https://example.com/old").await;
    let named = rename(&app, &owner, &id, &json!("Recipe")).await.json();
    assert_eq!(named["has_unpublished_changes"], false);
    let saved = save(&app, &owner, &id, &answers("link", "https://example.com/n")).await;
    assert_eq!(saved["name"], "Recipe");
    rename(&app, &owner, &id, &json!("Bread recipe")).await;
    let published = publish(&app, &owner, &id, &saved["revision"]).await;
    assert_eq!(published["name"], "Bread recipe");

    // Blank clears it.
    let cleared = rename(&app, &owner, &id, &json!("   ")).await;
    assert_eq!(cleared.status, 200, "{}", cleared.text());
    assert_eq!(cleared.json()["name"], Value::Null);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn an_invalid_name_or_a_foreign_account_changes_nothing(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner_a = owner(&app, "portfolio-a", IG).await;
    let owner_b = owner(&app, "portfolio-b", OTHER_IG).await;
    let id = live_automation(&app, &owner_a, "link", "https://example.com/a").await;

    // The limit counts characters, not bytes.
    let longest = "ç".repeat(80);
    assert_eq!(
        rename(&app, &owner_a, &id, &json!(longest)).await.status,
        200
    );
    for invalid in [json!("a".repeat(81)), json!("a\u{0}b"), json!("a\nb")] {
        assert_eq!(rename(&app, &owner_a, &id, &invalid).await.status, 422);
    }
    let missing = app
        .send_json(
            "PATCH",
            &owner_a.uri(&format!("/automations/{id}")),
            &owner_a.cookie,
            &json!({}),
        )
        .await;
    assert_eq!(missing.status, 422);
    assert_eq!(
        rename(&app, &owner_b, &id, &json!("Mine")).await.status,
        404
    );
    let foreign = app
        .send_json(
            "PATCH",
            &owner_a.uri(&format!("/automations/{id}")),
            &owner_b.cookie,
            &json!({"name": "Mine"}),
        )
        .await;
    assert_eq!(foreign.status, 404);
    assert_eq!(detail(&app, &owner_a, &id).await.json()["name"], longest);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn keyword_lists_are_capped_without_touching_what_is_live(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    let id = live_automation(&app, &owner, "link", "https://example.com/old").await;
    let words = |n: usize| (0..n).map(|i| format!("word{i}")).collect::<Vec<_>>();
    let mut form = answers("link", "https://example.com/new");

    for field in ["keywords", "exclude_keywords"] {
        let mut over = form.clone();
        over[field] = json!(words(101));
        let refused = app
            .send_json(
                "PUT",
                &owner.uri(&format!("/automations/{id}")),
                &owner.cookie,
                &json!({"toggles": {}, "answers": over}),
            )
            .await;
        assert_eq!(refused.status, 422);
        let errors = refused.json()["errors"].clone();
        assert_eq!(errors.as_array().unwrap().len(), 1, "{errors}");
        assert_eq!(errors[0]["field"], field);
        assert_eq!(errors[0]["index"], Value::Null);
        assert_eq!(errors[0]["code"], "too_many");
        assert_eq!(errors[0]["limit"], 100);
    }

    // Published before the cap existed: it keeps answering comments, also
    // after it is deactivated and reactivated.
    let mut tx = dmchat_db::account::begin(&app.pool, owner.account)
        .await
        .unwrap();
    sqlx::query("UPDATE trigger SET keywords = $1")
        .bind(words(150))
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    comment(&app, IG, Comment::new("18000000000000001", "word149")).await;
    assert_eq!(sends(&app, IG).len(), 1);
    for action in ["deactivate", "reactivate"] {
        assert_eq!(lifecycle(&app, &owner, &id, action).await.status, 200);
    }
    comment(&app, IG, Comment::new("18000000000000002", "word148")).await;
    assert_eq!(sends(&app, IG).len(), 2);

    form["keywords"] = json!(words(100));
    save(&app, &owner, &id, &form).await;
}
