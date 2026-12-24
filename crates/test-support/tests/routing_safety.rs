//! Routing safety (ADR-0003, ADR-0012): one run per contact, the most
//! specific trigger, human reply pauses, loop guards and per-contact
//! ordering.

use chrono::{DateTime, Duration, Utc};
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
const POST: &str = "8000000000000001";
const OTHER_POST: &str = "8000000000000002";
const OTHER_CONTACT: &str = "9000000000000002";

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

/// Creates, saves and activates a link automation sending `text`; returns
/// its id.
async fn live_automation(app: &TestApp, owner: &Owner, scope: Value, text: &str) -> Uuid {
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
    let mut answers = json!({
        "post_scope": "specific",
        "media_id": POST,
        "keywords": ["link"],
        "exclude_keywords": [],
        "include_replies": false,
        "link_text": text,
        "link_buttons": [{"title": "Open", "url": "https://example.com/guide"}]
    });
    for (key, value) in scope.as_object().unwrap() {
        answers[key] = value.clone();
    }
    let saved = app
        .send_json(
            "PUT",
            &owner.uri(&format!("/automations/{id}")),
            &owner.cookie,
            &json!({"toggles": {}, "answers": answers}),
        )
        .await;
    assert_eq!(saved.status, 200, "{}", saved.text());
    let revision = saved.json()["revision"].as_i64().unwrap();
    let active = app
        .send_json(
            "POST",
            &owner.uri(&format!("/automations/{id}/activate")),
            &owner.cookie,
            &json!({ "revision": revision }),
        )
        .await;
    assert_eq!(active.status, 200, "{}", active.text());
    id.parse().unwrap()
}

async fn deliver(app: &TestApp, payload: &Value) {
    assert_eq!(app.post_webhook(payload).await.status, 200);
}

async fn comment(app: &TestApp, comment: Comment) {
    deliver(app, &comment.delivery(IG)).await;
    app.drain_jobs().await;
}

async fn echo(app: &TestApp, mid: &str) {
    deliver(
        app,
        &fixtures::echo(IG, fixtures::CONTACT_ID, mid, "Hi, it's me"),
    )
    .await;
    app.drain_jobs().await;
}

/// Scripts the next private replies and messages to succeed with these ids.
fn script_sends(app: &TestApp, mids: &[&str]) {
    for mid in mids {
        app.graph.respond(
            GraphMethod::Post,
            &format!("/{IG}/messages"),
            json!({"recipient_id": fixtures::CONTACT_ID, "message_id": mid}),
        );
    }
}

/// Scripts the next `n` sends to fail with a temporary (throttling) error.
fn throttle_sends(app: &TestApp, n: usize) {
    for _ in 0..n {
        app.graph.fail(
            GraphMethod::Post,
            &format!("/{IG}/messages"),
            graph_error(4, None),
        );
    }
}

/// Outbound messages: `(comment_id, status, error_reason)`.
async fn outbox(app: &TestApp, owner: &Owner) -> Vec<(Option<String>, String, Option<String>)> {
    query(
        app,
        owner,
        "SELECT comment_id, status, error_reason FROM outbound_message ORDER BY created_at, comment_id",
    )
    .await
}

fn sends(app: &TestApp) -> Vec<GraphRequest> {
    app.graph
        .calls_to(GraphMethod::Post, &format!("/{IG}/messages"))
}

fn sent_text(request: &GraphRequest) -> String {
    request.body.as_ref().unwrap()["message"]["attachment"]["payload"]["text"]
        .as_str()
        .unwrap()
        .to_owned()
}

async fn query<T>(app: &TestApp, owner: &Owner, sql: &str) -> Vec<T>
where
    T: for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow> + Send + Unpin,
{
    let mut tx = dmchat_db::account::begin(&app.pool, owner.account)
        .await
        .unwrap();
    let rows = sqlx::query_as(sql).fetch_all(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
    rows
}

/// The contact of [`fixtures::CONTACT_ID`].
async fn contact_id(app: &TestApp, owner: &Owner) -> Uuid {
    let rows: Vec<(Uuid,)> = query(
        app,
        owner,
        &format!(
            "SELECT contact_id FROM contact_identity WHERE external_id = '{}'",
            fixtures::CONTACT_ID
        ),
    )
    .await;
    rows[0].0
}

async fn paused_until(app: &TestApp, owner: &Owner) -> Option<DateTime<Utc>> {
    let rows: Vec<(Option<DateTime<Utc>>,)> = query(
        app,
        owner,
        &format!(
            "SELECT c.paused_until FROM contact c JOIN contact_identity i ON i.contact_id = c.id
              WHERE i.external_id = '{}'",
            fixtures::CONTACT_ID
        ),
    )
    .await;
    rows.first().and_then(|r| r.0)
}

/// Puts the contact in a run that is waiting (Release 0 flows end right
/// away, so an active run is seeded): returns its id.
async fn seed_active_run(app: &TestApp, owner: &Owner, automation: Uuid) -> Uuid {
    let contact = contact_id(app, owner).await;
    let run = Uuid::new_v4();
    let mut tx = dmchat_db::account::begin(&app.pool, owner.account)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO run (id, account_id, automation_id, flow_version_id, contact_id, status,
                          created_at, updated_at)
         SELECT $1, a.account_id, a.id, a.live_flow_version_id, $3, 'waiting_delay', $4, $4
           FROM automation a WHERE a.id = $2",
    )
    .bind(run)
    .bind(automation)
    .bind(contact)
    .bind(app.clock_now() - Duration::hours(2))
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    run
}

async fn run_status(app: &TestApp, owner: &Owner, run: Uuid) -> (String, Option<String>) {
    let rows: Vec<(String, Option<String>)> = query(
        app,
        owner,
        &format!("SELECT status, cancel_reason FROM run WHERE id = '{run}'"),
    )
    .await;
    rows[0].clone()
}

async fn hold_reasons(app: &TestApp, owner: &Owner) -> Vec<(String, Option<String>)> {
    query(
        app,
        owner,
        "SELECT comment_id, hold_reason FROM comment_event ORDER BY comment_id",
    )
    .await
}

async fn put_settings(app: &TestApp, owner: &Owner, settings: Value) -> Value {
    let res = app
        .send_json("PUT", &owner.uri("/settings"), &owner.cookie, &settings)
        .await;
    assert_eq!(res.status, 200, "{}", res.text());
    res.json()
}

fn settings(pause: i64, steps: i64, runs: i64) -> Value {
    json!({
        "human_reply_pause_hours": pause,
        "max_steps_per_run": steps,
        "max_runs_per_contact_per_hour": runs
    })
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn only_the_most_specific_automation_runs(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    // Two automations on the same specific post compete before the
    // newer any-post automations. Only the newest specific one wins.
    live_automation(&app, &owner, json!({}), "Older specific post").await;
    app.advance(Duration::minutes(1));
    live_automation(&app, &owner, json!({}), "Newest specific post").await;
    app.advance(Duration::minutes(1));
    live_automation(
        &app,
        &owner,
        json!({"post_scope": "any", "media_id": null}),
        "Any post",
    )
    .await;
    app.advance(Duration::minutes(1));
    // Two any-post automations: the newest wins on ties.
    live_automation(
        &app,
        &owner,
        json!({"post_scope": "any", "media_id": null}),
        "Newest any post",
    )
    .await;

    comment(&app, Comment::new("18000000000000001", "link").on(POST)).await;
    comment(
        &app,
        Comment::new("18000000000000002", "link")
            .on(OTHER_POST)
            .by(OTHER_CONTACT),
    )
    .await;
    // Sends of one Instagram account are paced.
    app.advance(Duration::seconds(5));
    app.drain_jobs().await;

    let texts: Vec<String> = sends(&app).iter().map(sent_text).collect();
    assert_eq!(texts, ["Newest specific post", "Newest any post"]);
    let runs: Vec<(i64,)> = query(&app, &owner, "SELECT count(*) FROM run").await;
    assert_eq!(runs[0].0, 2);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_new_run_supersedes_the_contacts_active_run(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    let automation = live_automation(&app, &owner, json!({}), "Here").await;
    comment(&app, Comment::new("18000000000000001", "hello")).await;
    let waiting = seed_active_run(&app, &owner, automation).await;

    comment(&app, Comment::new("18000000000000002", "link")).await;

    assert_eq!(
        run_status(&app, &owner, waiting).await,
        ("cancelled".into(), Some("superseded".into()))
    );
    let wait_seq: Vec<(i32,)> = query(
        &app,
        &owner,
        &format!("SELECT wait_seq FROM run WHERE id = '{waiting}'"),
    )
    .await;
    assert_eq!(wait_seq[0].0, 1, "pending timers of the old run must no-op");
    assert_eq!(sends(&app).len(), 1);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_human_reply_pauses_the_contact_until_the_pause_expires(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    let automation = live_automation(&app, &owner, json!({}), "Here").await;
    app.graph.respond(
        GraphMethod::Post,
        &format!("/{IG}/messages"),
        json!({"recipient_id": fixtures::CONTACT_ID, "message_id": "mid.ours"}),
    );
    comment(&app, Comment::new("18000000000000001", "link")).await;
    assert_eq!(sends(&app).len(), 1);

    // The echo of our own private reply triggers nothing.
    echo(&app, "mid.ours").await;
    assert_eq!(paused_until(&app, &owner).await, None);

    // The owner replies from the Instagram app while a run is active.
    let active = seed_active_run(&app, &owner, automation).await;
    let replied_at = app.clock_now();
    echo(&app, "mid.human").await;
    assert_eq!(
        run_status(&app, &owner, active).await,
        ("cancelled".into(), Some("human_reply".into()))
    );
    assert_eq!(
        paused_until(&app, &owner).await,
        Some(replied_at + Duration::hours(24))
    );

    // Within the pause, a matching comment does nothing at all.
    app.advance(Duration::hours(23));
    comment(&app, Comment::new("18000000000000002", "link")).await;
    assert_eq!(sends(&app).len(), 1);
    assert!(
        app.graph
            .calls()
            .iter()
            .all(|c| !c.path.contains("18000000000000002")),
        "{:?}",
        app.graph.calls()
    );

    // After it expires, comments trigger again.
    app.advance(Duration::hours(1));
    comment(&app, Comment::new("18000000000000003", "link")).await;
    assert_eq!(sends(&app).len(), 2);

    assert_eq!(
        hold_reasons(&app, &owner).await,
        [
            ("18000000000000001".into(), None),
            ("18000000000000002".into(), Some("paused".into())),
            ("18000000000000003".into(), None),
        ]
    );
    let echoes: Vec<(String, String)> = query(
        &app,
        &owner,
        "SELECT mid, status FROM message_event ORDER BY mid",
    )
    .await;
    assert_eq!(
        echoes,
        [
            ("mid.human".into(), "human_reply".into()),
            ("mid.ours".into(), "recorded".into())
        ]
    );
}

/// Meta names one message differently in the Send API's answer and in the
/// echo webhook: `new_ig_dm_item:…` and `ig_dm_item:…`, encoded.
#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn an_echo_with_the_webhook_form_of_our_message_id_is_ours(pool: PgPool) {
    const SENT: &str =
        "bmV3X2lnX2RtX2l0ZAW06MTpJR01lc3NhZA2VJRDoxNzg0MDAwMDAwMDAwMDAwMTozNDAyOjEwMDAZD";
    const ECHOED: &str =
        "aWdfZAG1faXRlbToxOklHTWVzc2FnZAUlEOjE3ODQwMDAwMDAwMDAwMDAxOjM0MDI6MTAwMAZDZD";
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    live_automation(&app, &owner, json!({}), "Here").await;
    script_sends(&app, &[SENT]);
    comment(&app, Comment::new("18000000000000001", "link")).await;
    assert_eq!(sends(&app).len(), 1);

    echo(&app, ECHOED).await;
    assert_eq!(paused_until(&app, &owner).await, None);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_duplicated_echo_is_handled_once(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    live_automation(&app, &owner, json!({}), "Here").await;
    let payload = fixtures::echo(IG, fixtures::CONTACT_ID, "mid.human", "hey");
    deliver(&app, &payload).await;
    deliver(&app, &payload).await;
    app.drain_jobs().await;
    let echoes: Vec<(i64,)> = query(&app, &owner, "SELECT count(*) FROM message_event").await;
    assert_eq!(echoes[0].0, 1);
    // The owner wrote first: the recipient became a paused contact.
    assert!(paused_until(&app, &owner).await.is_some());
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn an_early_echo_of_our_send_waits_for_the_send_to_be_recorded(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    live_automation(&app, &owner, json!({}), "Here").await;
    comment(&app, Comment::new("18000000000000001", "hello")).await;
    let contact = contact_id(&app, &owner).await;
    // A send is on its way: its message id is not recorded yet.
    let outbound = Uuid::new_v4();
    let mut tx = dmchat_db::account::begin(&app.pool, owner.account)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO outbound_message (id, account_id, channel_account_id, contact_id, kind,
                                       idempotency_key, created_at)
         SELECT $1, account_id, id, $2, 'message', 'in-flight', $3 FROM channel_account",
    )
    .bind(outbound)
    .bind(contact)
    .bind(app.clock_now())
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();

    echo(&app, "mid.early").await;
    assert_eq!(paused_until(&app, &owner).await, None, "not decided yet");

    // The send is recorded; the retried echo matches it.
    let mut tx = dmchat_db::account::begin(&app.pool, owner.account)
        .await
        .unwrap();
    sqlx::query("UPDATE outbound_message SET status = 'sent', platform_message_id = 'mid.early'")
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    app.advance(Duration::seconds(2));
    app.drain_jobs().await;
    assert_eq!(paused_until(&app, &owner).await, None);

    // An unmatched echo still counts as a human reply once the grace ends,
    // even if a send stays unsettled.
    let mut tx = dmchat_db::account::begin(&app.pool, owner.account)
        .await
        .unwrap();
    sqlx::query("UPDATE outbound_message SET status = 'pending'")
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    echo(&app, "mid.human").await;
    assert_eq!(paused_until(&app, &owner).await, None);
    app.advance(Duration::seconds(31));
    app.drain_jobs().await;
    assert!(paused_until(&app, &owner).await.is_some());
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn the_pause_duration_and_guards_are_account_settings(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    let other = owner_b(&app).await;

    let current = app
        .with_cookie("GET", &owner.uri("/settings"), &owner.cookie)
        .await;
    assert_eq!(current.status, 200);
    assert_eq!(current.json(), settings(24, 50, 10));

    let rejected = app
        .send_json(
            "PUT",
            &owner.uri("/settings"),
            &owner.cookie,
            &settings(0, 1001, 10),
        )
        .await;
    assert_eq!(rejected.status, 422);
    assert_eq!(
        rejected.json()["errors"],
        json!([
            {"field": "human_reply_pause_hours", "min": 1, "max": 720},
            {"field": "max_steps_per_run", "min": 1, "max": 1000}
        ])
    );

    assert_eq!(
        put_settings(&app, &owner, settings(2, 20, 5)).await,
        settings(2, 20, 5)
    );

    // Account isolation: another session cannot read or change them.
    for (method, body) in [("GET", None), ("PUT", Some(settings(100, 100, 100)))] {
        let res = match body {
            Some(body) => {
                app.send_json(method, &owner.uri("/settings"), &other.cookie, &body)
                    .await
            }
            None => {
                app.with_cookie(method, &owner.uri("/settings"), &other.cookie)
                    .await
            }
        };
        assert_eq!(res.status, 404, "{method}");
    }
    assert_eq!(app.get(&owner.uri("/settings")).await.status, 401);
    let mine = app
        .with_cookie("GET", &other.uri("/settings"), &other.cookie)
        .await
        .json();
    assert_eq!(mine, settings(24, 50, 10));
    assert_eq!(
        app.with_cookie("GET", &owner.uri("/settings"), &owner.cookie)
            .await
            .json(),
        settings(2, 20, 5)
    );

    // The new pause duration applies to the next human reply.
    live_automation(&app, &owner, json!({}), "Here").await;
    let replied_at = app.clock_now();
    echo(&app, "mid.human").await;
    assert_eq!(
        paused_until(&app, &owner).await,
        Some(replied_at + Duration::hours(2))
    );
    app.advance(Duration::hours(2));
    comment(&app, Comment::new("18000000000000001", "link")).await;
    assert_eq!(sends(&app).len(), 1);
}

async fn owner_b(app: &TestApp) -> Owner {
    owner(app, "other-portfolio", "17840000000000002").await
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn the_runs_per_hour_guard_stops_a_flood_and_records_why(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    put_settings(&app, &owner, settings(24, 50, 2)).await;
    live_automation(&app, &owner, json!({}), "Here").await;

    for (n, id) in [
        "18000000000000001",
        "18000000000000002",
        "18000000000000003",
    ]
    .into_iter()
    .enumerate()
    {
        comment(&app, Comment::new(id, "link")).await;
        app.advance(Duration::minutes(10 * (n as i64 + 1)));
    }
    // Other contacts are not limited by this contact's runs.
    comment(
        &app,
        Comment::new("18000000000000004", "link").by(OTHER_CONTACT),
    )
    .await;
    assert_eq!(sends(&app).len(), 3);

    // An hour after the first runs, the contact can start runs again.
    app.advance(Duration::minutes(30));
    comment(&app, Comment::new("18000000000000005", "link")).await;
    assert_eq!(sends(&app).len(), 4);

    assert_eq!(
        hold_reasons(&app, &owner).await,
        [
            ("18000000000000001".into(), None),
            ("18000000000000002".into(), None),
            ("18000000000000003".into(), Some("max_runs_per_hour".into())),
            ("18000000000000004".into(), None),
            ("18000000000000005".into(), None),
        ]
    );
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn the_steps_guard_stops_a_runaway_run_and_records_why(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    put_settings(&app, &owner, settings(24, 1, 10)).await;
    let automation = live_automation(&app, &owner, json!({}), "Here").await;
    // A two-step flow version (a hand-written flow; Quick Automation flows of
    // Release 0 have one message step).
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let flow = json!({
        "start": a,
        "nodes": {
            a.to_string(): {"type": "send_message", "text": "one", "next": b},
            b.to_string(): {"type": "send_message", "text": "two", "next": null}
        }
    });
    let mut tx = dmchat_db::account::begin(&app.pool, owner.account)
        .await
        .unwrap();
    let version = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO flow_version (id, account_id, automation_id, number, flow, created_at)
         VALUES ($1, $2, $3, 2, $4, $5)",
    )
    .bind(version)
    .bind(owner.account)
    .bind(automation)
    .bind(&flow)
    .bind(app.clock_now())
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query("UPDATE trigger SET flow_version_id = $1")
        .bind(version)
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();

    comment(&app, Comment::new("18000000000000001", "link")).await;

    assert!(sends(&app).is_empty(), "{:?}", app.graph.calls());
    let runs: Vec<(String, Option<String>, i64)> = query(
        &app,
        &owner,
        "SELECT r.status, r.cancel_reason,
                (SELECT count(*) FROM step_execution s WHERE s.run_id = r.id)
           FROM run r",
    )
    .await;
    assert_eq!(
        runs,
        [("cancelled".into(), Some("max_steps_per_run".into()), 1)]
    );
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_contacts_events_are_handled_in_arrival_order(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    live_automation(&app, &owner, json!({}), "Here").await;
    script_sends(&app, &["mid.1", "mid.2"]);

    // Comment, then human reply: the comment is answered, then the pause.
    deliver(
        &app,
        &Comment::new("18000000000000001", "link").delivery(IG),
    )
    .await;
    deliver(
        &app,
        &fixtures::echo(IG, fixtures::CONTACT_ID, "mid.human", "me"),
    )
    .await;
    // A batch: an echo to another contact, the first contact's second
    // comment and a third contact's comment.
    deliver(
        &app,
        &fixtures::delivery(vec![
            fixtures::echo_entry(IG, OTHER_CONTACT, "mid.other", "me"),
            Comment::new("18000000000000002", "link")
                .by(fixtures::CONTACT_ID)
                .entry(IG),
            Comment::new("18000000000000003", "link")
                .by("9000000000000003")
                .entry(IG),
        ]),
    )
    .await;
    app.drain_jobs().await;
    // The human reply waited for the private reply to be recorded (it might
    // have been its echo); the first contact's later comment waited behind it.
    app.advance(Duration::seconds(2));
    app.drain_jobs().await;
    // The third contact's reply is paced behind the first.
    app.advance(Duration::seconds(5));
    app.drain_jobs().await;

    // The first contact: answered, then paused, so their later comment is
    // held. The third contact is answered.
    let recipients: Vec<Value> = sends(&app)
        .into_iter()
        .map(|r| r.body.unwrap()["recipient"].clone())
        .collect();
    assert_eq!(
        recipients,
        [
            json!({"comment_id": "18000000000000001"}),
            json!({"comment_id": "18000000000000003"})
        ]
    );
    assert_eq!(
        hold_reasons(&app, &owner).await,
        [
            ("18000000000000001".into(), None),
            ("18000000000000002".into(), Some("paused".into())),
            ("18000000000000003".into(), None),
        ]
    );
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_busy_contact_does_not_hold_back_other_contacts(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    live_automation(&app, &owner, json!({}), "Here").await;
    comment(&app, Comment::new("18000000000000001", "hello")).await;
    let busy = contact_id(&app, &owner).await;

    // Another worker holds the first contact's lock.
    let mut holder = app.pool.begin().await.unwrap();
    assert!(
        dmchat_jobs::try_lock_partition(
            &mut holder,
            &dmchat_jobs::contact_partition_key(owner.account, busy)
        )
        .await
        .unwrap()
    );
    deliver(
        &app,
        &Comment::new("18000000000000002", "link").delivery(IG),
    )
    .await;
    deliver(
        &app,
        &Comment::new("18000000000000003", "link")
            .by(OTHER_CONTACT)
            .delivery(IG),
    )
    .await;
    app.drain_jobs().await;
    let recipients: Vec<Value> = sends(&app)
        .into_iter()
        .map(|r| r.body.unwrap()["recipient"].clone())
        .collect();
    assert_eq!(recipients, [json!({"comment_id": "18000000000000003"})]);

    // Once the lock is released, the busy contact's comment is handled.
    holder.rollback().await.unwrap();
    app.advance(Duration::seconds(5));
    app.drain_jobs().await;
    assert_eq!(sends(&app).len(), 2);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_human_reply_withdraws_the_contacts_queued_messages(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    live_automation(&app, &owner, json!({}), "Here").await;
    // The private reply is throttled: retried at +10 s, +30 s, +70 s.
    throttle_sends(&app, 3);
    comment(&app, Comment::new("18000000000000001", "link")).await;

    // The owner replies by hand. The echo waits out the grace (the private
    // reply might have been on its way), then counts as a human reply.
    echo(&app, "mid.human").await;
    for _ in 0..4 {
        app.advance(Duration::seconds(10));
        app.drain_jobs().await;
    }
    assert!(paused_until(&app, &owner).await.is_some());
    assert_eq!(
        outbox(&app, &owner).await,
        [(
            Some("18000000000000001".into()),
            "failed".into(),
            Some("human_reply".into())
        )]
    );

    // The retry that comes later sends nothing.
    let attempts = sends(&app).len();
    app.advance(Duration::minutes(5));
    app.drain_jobs().await;
    assert_eq!(sends(&app).len(), attempts);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_new_run_withdraws_the_queued_messages_of_earlier_runs(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    live_automation(&app, &owner, json!({}), "Here").await;
    throttle_sends(&app, 1);
    comment(&app, Comment::new("18000000000000001", "link")).await;

    // Before the retry, the contact comments again: only the newer run speaks.
    comment(&app, Comment::new("18000000000000002", "link")).await;
    app.advance(Duration::minutes(5));
    app.drain_jobs().await;

    let recipients: Vec<Value> = sends(&app)
        .into_iter()
        .map(|r| r.body.unwrap()["recipient"].clone())
        .collect();
    assert_eq!(
        recipients,
        [
            json!({"comment_id": "18000000000000001"}),
            json!({"comment_id": "18000000000000002"})
        ],
        "one throttled attempt, then the newer run's reply"
    );
    assert_eq!(
        outbox(&app, &owner).await,
        [
            (
                Some("18000000000000001".into()),
                "failed".into(),
                Some("superseded".into())
            ),
            (Some("18000000000000002".into()), "sent".into(), None),
        ]
    );
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_send_recorded_without_a_message_id_keeps_its_echo_undecided(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    live_automation(&app, &owner, json!({}), "Here").await;
    // Meta answers the private reply without a message id.
    app.graph.respond(
        GraphMethod::Post,
        &format!("/{IG}/messages"),
        json!({"recipient_id": fixtures::CONTACT_ID}),
    );
    comment(&app, Comment::new("18000000000000001", "link")).await;
    assert_eq!(sends(&app).len(), 1);

    // Its echo cannot be matched: it is not taken for a human reply at once.
    echo(&app, "mid.unrecorded").await;
    assert_eq!(paused_until(&app, &owner).await, None);
    let pending: Vec<(String,)> = query(&app, &owner, "SELECT status FROM message_event").await;
    assert_eq!(pending, [("pending".into(),)]);

    // After the grace it is decided like any unmatched echo.
    app.advance(Duration::seconds(31));
    app.drain_jobs().await;
    assert!(paused_until(&app, &owner).await.is_some());
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn echo_text_is_never_stored(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    deliver(
        &app,
        &fixtures::echo(IG, fixtures::CONTACT_ID, "mid.human", "a private note"),
    )
    .await;
    app.drain_jobs().await;
    let columns: Vec<(String,)> = query(
        &app,
        &owner,
        "SELECT column_name::text FROM information_schema.columns
          WHERE table_name = 'message_event' ORDER BY column_name",
    )
    .await;
    assert!(columns.iter().all(|(c,)| c != "text"), "{columns:?}");
    let rows: Vec<(String,)> = query(
        &app,
        &owner,
        "SELECT row_to_json(m)::text FROM message_event m",
    )
    .await;
    assert_eq!(rows.len(), 1);
    assert!(!rows[0].0.contains("private note"), "{}", rows[0].0);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn an_echo_racing_its_send_is_never_unknown(pool: PgPool) {
    use dmchat_db::run::{EchoMatch, classify_echo};
    let app = TestApp::new(pool).await;
    let owner = owner(&app, "portfolio", IG).await;
    live_automation(&app, &owner, json!({}), "Here").await;
    throttle_sends(&app, 1);
    comment(&app, Comment::new("18000000000000001", "link")).await;
    let contact = contact_id(&app, &owner).await;
    let since = app.clock_now() - Duration::seconds(30);
    let classify = || async {
        let mut tx = dmchat_db::account::begin(&app.pool, owner.account)
            .await
            .unwrap();
        let matched = classify_echo(&mut tx, owner.account, contact, "mid.race", since)
            .await
            .unwrap();
        tx.commit().await.unwrap();
        matched
    };
    assert_eq!(classify().await, EchoMatch::Unsettled);

    // The send job records the send but has not committed yet.
    let mut send = dmchat_db::account::begin(&app.pool, owner.account)
        .await
        .unwrap();
    sqlx::query("UPDATE outbound_message SET status = 'sent', platform_message_id = 'mid.race', sent_at = now()")
        .execute(&mut *send)
        .await
        .unwrap();
    assert_eq!(classify().await, EchoMatch::Unsettled);
    send.commit().await.unwrap();
    assert_eq!(classify().await, EchoMatch::Ours);
    assert_eq!(
        classify_echo(
            &mut dmchat_db::account::begin(&app.pool, owner.account)
                .await
                .unwrap(),
            owner.account,
            contact,
            "mid.other",
            since
        )
        .await
        .unwrap(),
        EchoMatch::Unknown
    );
}
