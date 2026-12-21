//! The automation lifecycle: edit an active automation (draft), publish,
//! deactivate, reactivate and delete.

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

async fn publish(app: &TestApp, owner: &Owner, id: &str, revision: &Value) -> Value {
    let published = app
        .send_json(
            "POST",
            &owner.uri(&format!("/automations/{id}/activate")),
            &owner.cookie,
            &json!({ "revision": revision }),
        )
        .await;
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
    app.drain_jobs().await;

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
    app.drain_jobs().await;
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
    app.drain_jobs().await;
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
