//! Activity: an automation's runs, newest first, and each run's steps,
//! messages and reasons, read through the API.

use chrono::Duration;
use dmchat_channel_instagram::graph::{GraphError, GraphMethod};
use dmchat_test_support::{
    TestApp,
    fixtures::{self, Comment, MEDIA_ID},
    graph_error,
};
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

/// Creates, saves and activates a link automation with the given toggles.
async fn live_automation(app: &TestApp, owner: &Owner, toggles: Value) -> String {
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
    let saved = app
        .send_json(
            "PUT",
            &owner.uri(&format!("/automations/{id}")),
            &owner.cookie,
            &json!({
                "toggles": toggles,
                "answers": {
                    "post_scope": "specific",
                    "media_id": MEDIA_ID,
                    "keywords": ["link"],
                    "public_reply_variants": ["Check your DMs"],
                    "welcome_text": "Welcome!",
                    "welcome_button_title": "Send me the link",
                    "link_text": "Here is the guide 👇",
                    "link_buttons": [
                        {"title": "Read the guide", "url": "https://example.com/guide"}
                    ]
                }
            }),
        )
        .await;
    assert_eq!(saved.status, 200, "{}", saved.text());
    let active = app
        .send_json(
            "POST",
            &owner.uri(&format!("/automations/{id}/activate")),
            &owner.cookie,
            &json!({"revision": saved.json()["revision"]}),
        )
        .await;
    assert_eq!(active.status, 200, "{}", active.text());
    id
}

async fn comment(app: &TestApp, ig: &str, comment: Comment) {
    assert_eq!(app.post_webhook(&comment.delivery(ig)).await.status, 200);
    app.drain_jobs().await;
}

/// Lets paced sends (one per interval per Instagram account) go out.
async fn deliver(app: &TestApp) {
    for _ in 0..12 {
        app.advance(Duration::seconds(5));
        app.drain_jobs().await;
    }
}

async fn get(app: &TestApp, owner: &Owner, path: &str) -> Value {
    let res = app
        .with_cookie("GET", &owner.uri(path), &owner.cookie)
        .await;
    assert_eq!(res.status, 200, "{}", res.text());
    res.json()
}

async fn runs(app: &TestApp, owner: &Owner, automation: &str) -> Vec<Value> {
    get(app, owner, &format!("/automations/{automation}/runs")).await["runs"]
        .as_array()
        .unwrap()
        .clone()
}

async fn run(app: &TestApp, owner: &Owner, automation: &str, run: &Value) -> Value {
    let id = run["id"].as_str().unwrap();
    get(app, owner, &format!("/automations/{automation}/runs/{id}")).await
}

/// Changes a run's stored state, as the code that cancels or fails runs does.
async fn end_run(app: &TestApp, owner: &Owner, id: &str, status: &str, column: &str, why: &str) {
    let mut tx = dmchat_db::account::begin(&app.pool, owner.account)
        .await
        .unwrap();
    sqlx::query(&format!(
        "UPDATE run SET status = $2, {column} = $3, ended_at = now() WHERE id = $1"
    ))
    .bind(id.parse::<Uuid>().unwrap())
    .bind(status)
    .bind(why)
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_comment_to_link_run_shows_its_steps_and_sent_messages(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    let automation = live_automation(
        &app,
        &owner,
        json!({"like_comment": true, "public_reply": true}),
    )
    .await;
    let started = app.clock_now();
    comment(
        &app,
        IG,
        Comment::new("c1", "link please").named("ana.example"),
    )
    .await;
    deliver(&app).await;

    let list = runs(&app, &owner, &automation).await;
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["outcome"], "completed");
    assert_eq!(list[0]["username"], "ana.example");
    assert_eq!(list[0]["failed_messages"], 0);
    assert_eq!(
        list[0]["started_at"]
            .as_str()
            .unwrap()
            .parse::<chrono::DateTime<chrono::Utc>>()
            .unwrap(),
        started
    );

    let detail = run(&app, &owner, &automation, &list[0]).await;
    assert_eq!(detail["outcome"], "completed");
    assert_eq!(detail["comment_text"], "link please");
    assert_eq!(detail["flow_version"], 1);
    assert_eq!(detail["cancel_reason"], Value::Null);
    let steps: Vec<_> = detail["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["node_type"].as_str().unwrap())
        .collect();
    assert_eq!(steps, ["like_comment", "public_reply", "send_message"]);
    let messages: Vec<_> = detail["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| (m["kind"].clone(), m["status"].clone(), m["text"].clone()))
        .collect();
    assert_eq!(
        messages,
        [
            (json!("like"), json!("sent"), Value::Null),
            (
                json!("public_reply"),
                json!("sent"),
                json!("Check your DMs")
            ),
            (
                json!("private_reply"),
                json!("sent"),
                json!("Here is the guide 👇")
            ),
        ]
    );
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn cancelled_and_failed_runs_show_their_reason(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    let automation = live_automation(&app, &owner, json!({})).await;
    // Meta refuses the private reply of this comment.
    app.graph.fail(
        GraphMethod::Post,
        &format!("/{IG}/messages"),
        graph_error(-1, Some(2_534_023)),
    );
    comment(
        &app,
        IG,
        Comment::new("refused", "link").by("9000000000000001"),
    )
    .await;
    app.advance(Duration::minutes(1));
    comment(
        &app,
        IG,
        Comment::new("cancelled", "link").by("9000000000000002"),
    )
    .await;
    app.advance(Duration::minutes(1));
    comment(
        &app,
        IG,
        Comment::new("failed", "link").by("9000000000000003"),
    )
    .await;
    deliver(&app).await;

    let list = runs(&app, &owner, &automation).await;
    let ids: Vec<_> = list.iter().map(|r| r["id"].as_str().unwrap()).collect();
    end_run(
        &app,
        &owner,
        ids[0],
        "failed",
        "error",
        "flow version is invalid",
    )
    .await;
    end_run(
        &app,
        &owner,
        ids[1],
        "cancelled",
        "cancel_reason",
        "superseded",
    )
    .await;

    let list = runs(&app, &owner, &automation).await;
    assert_eq!(list[0]["outcome"], "failed");
    assert_eq!(list[0]["error"], "flow version is invalid");
    assert_eq!(list[1]["outcome"], "cancelled");
    assert_eq!(list[1]["cancel_reason"], "superseded");
    assert_eq!(list[2]["outcome"], "completed");
    assert_eq!(list[2]["failed_messages"], 1);

    let cancelled = run(&app, &owner, &automation, &list[1]).await;
    assert_eq!(cancelled["cancel_reason"], "superseded");
    let refused = run(&app, &owner, &automation, &list[2]).await;
    let message = &refused["messages"][0];
    assert_eq!(message["kind"], "private_reply");
    assert_eq!(message["status"], "failed");
    assert_eq!(message["error_reason"], "private reply already used");
    assert_eq!(message["error_code"], -1);
    assert_eq!(message["error_subcode"], 2_534_023);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn runs_are_paginated_newest_first(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    let automation = live_automation(&app, &owner, json!({})).await;
    for n in 1..=5 {
        // Two runs share a start time: the cursor must still split them.
        if n != 3 {
            app.advance(Duration::seconds(1));
        }
        comment(
            &app,
            IG,
            Comment::new(&format!("c{n}"), "link")
                .by(&format!("900000000000000{n}"))
                .named(&format!("contact{n}")),
        )
        .await;
    }
    let mut seen = Vec::new();
    let mut cursor: Option<String> = None;
    let mut pages = 0;
    loop {
        let query = match &cursor {
            Some(c) => format!("?limit=2&cursor={c}"),
            None => "?limit=2".into(),
        };
        let page = get(
            &app,
            &owner,
            &format!("/automations/{automation}/runs{query}"),
        )
        .await;
        pages += 1;
        let page_runs = page["runs"].as_array().unwrap();
        assert!(page_runs.len() <= 2);
        seen.extend(
            page_runs
                .iter()
                .map(|r| r["username"].as_str().unwrap().to_owned()),
        );
        match page["next_cursor"].as_str() {
            Some(next) => cursor = Some(next.to_owned()),
            None => break,
        }
    }
    assert_eq!(pages, 3);
    // Newest first; the tie between contact2 and contact3 is broken by id.
    assert_eq!(seen.len(), 5);
    assert_eq!(&seen[0..2], ["contact5", "contact4"]);
    assert_eq!(seen[4], "contact1");
    let mut unique = seen.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), 5);

    for bad in ["?cursor=nope", "?limit=0", "?limit=101"] {
        let res = app
            .with_cookie(
                "GET",
                &owner.uri(&format!("/automations/{automation}/runs{bad}")),
                &owner.cookie,
            )
            .await;
        assert_eq!(res.status, 400, "{bad}");
    }
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn activity_of_one_account_is_never_visible_from_another(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let a = owner(&app, "portfolio-a", IG).await;
    let b = owner(&app, "portfolio-b", OTHER_IG).await;
    let automation = live_automation(&app, &a, json!({})).await;
    comment(&app, IG, Comment::new("c1", "link")).await;
    let run_id = runs(&app, &a, &automation).await[0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let list = format!("/automations/{automation}/runs");
    let detail = format!("{list}/{run_id}");

    for path in [&list, &detail] {
        // B's session cannot open A's Account…
        let res = app.with_cookie("GET", &a.uri(path), &b.cookie).await;
        assert_eq!(res.status, 404, "{path}");
        // …and A's automation and run do not exist inside B's Account.
        let res = app.with_cookie("GET", &b.uri(path), &b.cookie).await;
        assert_eq!(res.status, 404, "{path}");
        // No session at all.
        assert_eq!(app.get(&a.uri(path)).await.status, 401, "{path}");
    }
    // A run is only reachable through its own automation.
    let other = live_automation(&app, &a, json!({})).await;
    let res = app
        .with_cookie(
            "GET",
            &a.uri(&format!("/automations/{other}/runs/{run_id}")),
            &a.cookie,
        )
        .await;
    assert_eq!(res.status, 404);
    assert!(runs(&app, &a, &other).await.is_empty());
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn ambiguous_deliveries_show_as_unknown_not_as_not_sent(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    let automation = live_automation(&app, &owner, json!({})).await;
    let path = format!("/{IG}/messages");

    // The request went out but its answer never came back.
    app.graph.fail(
        GraphMethod::Post,
        &path,
        GraphError::Transport("response timed out".into()),
    );
    comment(
        &app,
        IG,
        Comment::new("timeout", "link").by("9000000000000001"),
    )
    .await;
    deliver(&app).await;

    // Instagram accepted the request, then the worker lost the result.
    sqlx::raw_sql(
        "CREATE FUNCTION lose_result() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN RAISE EXCEPTION 'lost result'; END $$;
        CREATE TRIGGER lose_result BEFORE UPDATE ON outbound_message
        FOR EACH ROW WHEN (NEW.status = 'sent') EXECUTE FUNCTION lose_result()",
    )
    .execute(&app.migrator)
    .await
    .unwrap();
    comment(
        &app,
        IG,
        Comment::new("crash", "link").by("9000000000000002"),
    )
    .await;
    deliver(&app).await;
    sqlx::query("DROP TRIGGER lose_result ON outbound_message")
        .execute(&app.migrator)
        .await
        .unwrap();
    app.advance(Duration::minutes(6));
    app.drain_jobs().await;

    let list = runs(&app, &owner, &automation).await;
    assert_eq!(list.len(), 2);
    for (run_summary, reason) in list.iter().zip([
        "delivery unknown after interrupted send",
        "delivery unknown after transport error",
    ]) {
        assert_eq!(run_summary["failed_messages"], 0);
        assert_eq!(run_summary["unknown_messages"], 1);
        let detail = run(&app, &owner, &automation, run_summary).await;
        assert_eq!(detail["messages"][0]["status"], "unknown");
        assert_eq!(detail["messages"][0]["error_reason"], reason);
    }
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_run_started_by_a_welcome_tap_shows_how_it_started(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    let automation = live_automation(&app, &owner, json!({"welcome_message": true})).await;
    comment(&app, IG, Comment::new("c1", "link")).await;
    deliver(&app).await;
    let welcome = app
        .graph
        .calls_to(GraphMethod::Post, &format!("/{IG}/messages"))
        .pop()
        .unwrap();
    let token = welcome.body.unwrap()["message"]["attachment"]["payload"]["buttons"][0]["payload"]
        .as_str()
        .unwrap()
        .to_owned();
    app.advance(Duration::seconds(5));
    let tap = json!({
        "sender": {"id": fixtures::CONTACT_ID},
        "recipient": {"id": IG},
        "postback": {"mid": "tap-1", "title": "Send me the link", "payload": token}
    });
    let delivery = fixtures::delivery(vec![json!({"id": IG, "messaging": [tap]})]);
    assert_eq!(app.post_webhook(&delivery).await.status, 200);
    app.drain_jobs().await;
    deliver(&app).await;

    let list = runs(&app, &owner, &automation).await;
    let started: Vec<_> = list.iter().map(|r| r["started_by"].clone()).collect();
    assert_eq!(started, [json!("tap"), json!("comment")]);

    let tapped = run(&app, &owner, &automation, &list[0]).await;
    assert_eq!(tapped["started_by"], "tap");
    assert_eq!(tapped["comment_text"], Value::Null);
    assert_eq!(tapped["messages"][0]["kind"], "message");
    assert_eq!(tapped["messages"][0]["status"], "sent");
    assert_eq!(tapped["messages"][0]["text"], "Here is the guide 👇");

    let commented = run(&app, &owner, &automation, &list[1]).await;
    assert_eq!(commented["started_by"], "comment");
    assert_eq!(commented["messages"][0]["kind"], "private_reply");
    assert_eq!(commented["messages"][0]["status"], "sent");
}
