//! Held events: matching comments and taps that started nothing are listed
//! with the reason, and the owner can resume a paused contact.

use chrono::{DateTime, Duration, Utc};
use dmchat_channel_instagram::graph::GraphMethod;
use dmchat_db::{account, contact};
use dmchat_test_support::{
    TestApp, TestResponse,
    fixtures::{self, CONTACT_ID, Comment, MEDIA_ID},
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
    async fn new(app: &TestApp, business: &str, ig: &str) -> Self {
        let (cookie, account) = app.sign_in_account(business, ig).await;
        Self { cookie, account }
    }

    fn uri(&self, path: &str) -> String {
        format!("/api/accounts/{}{path}", self.account)
    }

    async fn held(&self, app: &TestApp, query: &str) -> Value {
        let res = app
            .with_cookie(
                "GET",
                &self.uri(&format!("/held-events{query}")),
                &self.cookie,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text());
        res.json()
    }

    async fn resume(&self, app: &TestApp, contact: &str) -> TestResponse {
        let uri = self.uri(&format!("/contacts/{contact}/resume"));
        app.with_cookie("POST", &uri, &self.cookie).await
    }
}

/// Activates a link automation for the keyword "link", with a welcome button.
/// Returns the automation's URI.
async fn live_automation(app: &TestApp, owner: &Owner) -> String {
    let created = app
        .send_json(
            "POST",
            &owner.uri("/automations"),
            &owner.cookie,
            &json!({"template_id": "comment-to-dm-link", "language": "en"}),
        )
        .await;
    assert_eq!(created.status, 201, "{}", created.text());
    let uri = owner.uri(&format!(
        "/automations/{}",
        created.json()["id"].as_str().unwrap()
    ));
    let saved = app
        .send_json(
            "PUT",
            &uri,
            &owner.cookie,
            &json!({
                "toggles": {"welcome_message": true},
                "answers": {
                    "post_scope": "specific",
                    "media_id": MEDIA_ID,
                    "keywords": ["link"],
                    "welcome_text": "Welcome!",
                    "welcome_button_title": "Send it",
                    "link_text": "Here is the guide",
                    "link_buttons": [{"title": "Read", "url": "https://example.com/guide"}]
                }
            }),
        )
        .await;
    assert_eq!(saved.status, 200, "{}", saved.text());
    let active = app
        .send_json(
            "POST",
            &format!("{uri}/activate"),
            &owner.cookie,
            &json!({"revision": saved.json()["revision"]}),
        )
        .await;
    assert_eq!(active.status, 200, "{}", active.text());
    uri
}

async fn deliver(app: &TestApp, payload: &Value) {
    assert_eq!(app.post_webhook(payload).await.status, 200);
    app.drain_jobs().await;
}

async fn comment(app: &TestApp, id: &str, text: &str) {
    deliver(app, &Comment::new(id, text).delivery(IG)).await;
}

async fn comment_by(app: &TestApp, from: &str, id: &str, text: &str) {
    deliver(app, &Comment::new(id, text).by(from).delivery(IG)).await;
}

/// The stored text of every held comment, by platform id, listed or not.
async fn stored(app: &TestApp, owner: &Owner) -> Vec<(String, String)> {
    let mut tx = account::begin(&app.pool, owner.account).await.unwrap();
    sqlx::query_as(
        "SELECT comment_id, text FROM comment_event WHERE hold_reason IS NOT NULL
          ORDER BY comment_id",
    )
    .fetch_all(&mut *tx)
    .await
    .unwrap()
}

fn texts(page: &Value) -> Vec<&str> {
    let events = page["events"].as_array().unwrap();
    events.iter().map(|e| e["text"].as_str().unwrap()).collect()
}

async fn clear(app: &TestApp, owner: &Owner, cookie: &str) -> u16 {
    app.with_cookie("DELETE", &owner.uri("/held-events"), cookie)
        .await
        .status
        .as_u16()
}

async fn human_reply(app: &TestApp, ig: &str, mid: &str) {
    deliver(app, &fixtures::echo(ig, CONTACT_ID, mid, "Hi, it's me")).await;
}

async fn tap(app: &TestApp, mid: &str, payload: &str) {
    let item = json!({
        "sender": {"id": CONTACT_ID},
        "recipient": {"id": IG},
        "postback": {"mid": mid, "title": "Tap", "payload": payload}
    });
    deliver(
        app,
        &fixtures::delivery(vec![json!({"id": IG, "messaging": [item]})]),
    )
    .await;
}

fn sends(app: &TestApp) -> usize {
    app.graph
        .calls_to(GraphMethod::Post, &format!("/{IG}/messages"))
        .len()
}

async fn runs(app: &TestApp, owner: &Owner) -> i64 {
    let mut tx = account::begin(&app.pool, owner.account).await.unwrap();
    sqlx::query_scalar("SELECT count(*) FROM run")
        .fetch_one(&mut *tx)
        .await
        .unwrap()
}

/// The Account's only contact: its id and until when it is paused.
async fn only_contact(app: &TestApp, owner: &Owner) -> (Uuid, Option<DateTime<Utc>>) {
    let mut tx = account::begin(&app.pool, owner.account).await.unwrap();
    sqlx::query_as("SELECT id, paused_until FROM contact")
        .fetch_one(&mut *tx)
        .await
        .unwrap()
}

/// Waits until some statement in this test's database is blocked by a lock.
async fn until_blocked(app: &TestApp) {
    for _ in 0..1000 {
        let blocked: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM pg_stat_activity
                             WHERE datname = current_database() AND wait_event_type = 'Lock')",
        )
        .fetch_one(&app.pool)
        .await
        .unwrap();
        if blocked {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("nothing waited for the open transaction");
}

fn time(value: &Value) -> DateTime<Utc> {
    value.as_str().unwrap().parse().unwrap()
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_held_comment_is_listed_and_a_resumed_contact_starts_runs_again(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = Owner::new(&app, "portfolio", IG).await;
    live_automation(&app, &owner).await;
    let paused_at = app.clock_now();
    human_reply(&app, IG, "mid.human").await;
    app.advance(Duration::minutes(5));
    comment(&app, "c1", "the link please").await;
    // A comment that matches no trigger was not held back.
    comment(&app, "c2", "hello").await;

    let page = owner.held(&app, "").await;
    let events = page["events"].as_array().unwrap();
    assert_eq!(events.len(), 1, "{page}");
    let event = &events[0];
    assert_eq!(event["kind"], "comment");
    assert_eq!(event["text"], "the link please");
    assert_eq!(event["reason"], "paused");
    assert_eq!(event["username"], format!("contact_{CONTACT_ID}"));
    assert_eq!(time(&event["received_at"]), app.clock_now());
    assert_eq!(
        time(&event["paused_until"]),
        paused_at + Duration::hours(24)
    );
    assert_eq!(page["next_cursor"], Value::Null);

    let id = event["contact_id"].as_str().unwrap();
    assert_eq!(owner.resume(&app, id).await.status, 204);
    app.drain_jobs().await;
    // The pause is over, but the held comment is not replayed.
    let page = owner.held(&app, "").await;
    assert_eq!(page["events"][0]["reason"], "paused");
    assert_eq!(page["events"][0]["paused_until"], Value::Null);
    assert_eq!((runs(&app, &owner).await, sends(&app)), (0, 0));

    comment(&app, "c3", "link").await;
    assert_eq!((runs(&app, &owner).await, sends(&app)), (1, 1));
    // Resuming a contact that is not paused changes nothing.
    assert_eq!(owner.resume(&app, id).await.status, 204);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn an_expired_pause_is_not_shown_as_a_pause(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = Owner::new(&app, "portfolio", IG).await;
    live_automation(&app, &owner).await;
    human_reply(&app, IG, "mid.human").await;
    comment(&app, "c1", "link").await;
    app.advance(Duration::hours(24));
    let page = owner.held(&app, "").await;
    assert_eq!(page["events"][0]["reason"], "paused");
    assert_eq!(page["events"][0]["paused_until"], Value::Null);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn held_taps_and_comments_share_one_list_without_invalid_payloads(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = Owner::new(&app, "portfolio", IG).await;
    let automation = live_automation(&app, &owner).await;
    let limited = app
        .send_json(
            "PUT",
            &owner.uri("/settings"),
            &owner.cookie,
            &json!({
                "human_reply_pause_hours": 24,
                "max_steps_per_run": 50,
                "max_runs_per_contact_per_hour": 1
            }),
        )
        .await;
    assert_eq!(limited.status, 200);
    comment(&app, "c1", "link").await;
    let sent = app
        .graph
        .calls_to(GraphMethod::Post, &format!("/{IG}/messages"));
    let button =
        sent[0].body.as_ref().unwrap()["message"]["attachment"]["payload"]["buttons"][0]["payload"]
            .as_str()
            .unwrap()
            .to_owned();

    app.advance(Duration::minutes(1));
    comment(&app, "c2", "link again").await;
    app.advance(Duration::minutes(1));
    tap(&app, "forged", "not-a-signed-payload").await;
    app.advance(Duration::minutes(1));
    human_reply(&app, IG, "mid.human").await;
    tap(&app, "paused", &button).await;
    app.advance(Duration::minutes(1));
    let off = app
        .with_cookie("POST", &format!("{automation}/deactivate"), &owner.cookie)
        .await;
    assert_eq!(off.status, 200);
    tap(&app, "inactive", &button).await;

    let list = |page: &Value| -> Vec<(String, String, Value)> {
        page["events"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| {
                (
                    e["kind"].as_str().unwrap().into(),
                    e["reason"].as_str().unwrap().into(),
                    e["text"].clone(),
                )
            })
            .collect()
    };
    let expected = [
        ("tap".into(), "inactive_automation".into(), Value::Null),
        ("tap".into(), "paused".into(), Value::Null),
        (
            "comment".into(),
            "max_runs_per_hour".into(),
            json!("link again"),
        ),
    ];
    assert_eq!(list(&owner.held(&app, "").await), expected);

    // The same list, one event per page.
    let mut paged = Vec::new();
    let mut query = "?limit=1".to_owned();
    loop {
        let page = owner.held(&app, &query).await;
        paged.extend(list(&page));
        match page["next_cursor"].as_str() {
            Some(cursor) => query = format!("?limit=1&cursor={cursor}"),
            None => break,
        }
    }
    assert_eq!(paged, expected);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn pages_split_events_received_at_the_same_time(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = Owner::new(&app, "portfolio", IG).await;
    live_automation(&app, &owner).await;
    human_reply(&app, IG, "mid.human").await;
    for n in 0..5 {
        comment(&app, &format!("c{n}"), &format!("link {n}")).await;
    }
    let first = owner.held(&app, "?limit=3").await;
    let cursor = first["next_cursor"].as_str().unwrap();
    let last = owner.held(&app, &format!("?limit=3&cursor={cursor}")).await;
    assert_eq!(last["next_cursor"], Value::Null);
    let mut texts: Vec<&str> = [&first, &last]
        .iter()
        .flat_map(|p| p["events"].as_array().unwrap())
        .map(|e| e["text"].as_str().unwrap())
        .collect();
    assert_eq!(first["events"].as_array().unwrap().len(), 3);
    texts.sort();
    assert_eq!(texts, ["link 0", "link 1", "link 2", "link 3", "link 4"]);

    for query in ["?limit=0", "?limit=101", "?cursor=nonsense"] {
        let uri = owner.uri(&format!("/held-events{query}"));
        let res = app.with_cookie("GET", &uri, &owner.cookie).await;
        assert_eq!(res.status, 400, "{query}");
    }
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn other_accounts_cannot_see_held_events_or_resume_contacts(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let a = Owner::new(&app, "portfolio", IG).await;
    let b = Owner::new(&app, "other-portfolio", OTHER_IG).await;
    live_automation(&app, &a).await;
    human_reply(&app, IG, "mid.human").await;
    comment(&app, "c1", "link").await;
    let (contact, paused) = only_contact(&app, &a).await;
    assert!(paused.is_some());
    let contact = contact.to_string();

    assert_eq!(b.held(&app, "").await["events"], json!([]));
    // Through B's own Account, A's contact does not exist.
    assert_eq!(b.resume(&app, &contact).await.status, 404);
    // A's Account does not exist for B, and nobody gets in without a session.
    let list = a.uri("/held-events");
    let resume = a.uri(&format!("/contacts/{contact}/resume"));
    for (method, uri) in [("GET", &list), ("POST", &resume)] {
        assert_eq!(app.with_cookie(method, uri, &b.cookie).await.status, 404);
        assert_eq!(app.with_cookie(method, uri, "").await.status, 401);
    }
    assert_eq!(only_contact(&app, &a).await.1, paused);

    let unknown = Uuid::new_v4().to_string();
    assert_eq!(a.resume(&app, &unknown).await.status, 404);
}

/// Resuming takes no contact lock: the contact's row orders it with a human
/// reply. A reply handled while the resume commits must still pause.
#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_human_reply_racing_a_resume_is_not_lost(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = Owner::new(&app, "portfolio", IG).await;
    human_reply(&app, IG, "mid.first").await;
    let (contact, _) = only_contact(&app, &owner).await;
    app.advance(Duration::hours(1));

    let mut resuming = account::begin(&app.pool, owner.account).await.unwrap();
    assert!(
        contact::resume(&mut resuming, owner.account, contact)
            .await
            .unwrap()
    );
    tokio::join!(human_reply(&app, IG, "mid.second"), async {
        until_blocked(&app).await;
        resuming.commit().await.unwrap();
    });
    assert_eq!(
        only_contact(&app, &owner).await.1,
        Some(app.clock_now() + Duration::hours(24))
    );
}

/// The other order: a resume that arrives while a human reply commits waits
/// for it and then ends the pause.
#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_resume_racing_a_human_reply_applies_after_it(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = Owner::new(&app, "portfolio", IG).await;
    human_reply(&app, IG, "mid.first").await;
    let (contact, _) = only_contact(&app, &owner).await;

    let mut replying = account::begin(&app.pool, owner.account).await.unwrap();
    let until = app.clock_now() + Duration::hours(48);
    contact::pause(&mut replying, owner.account, contact, until)
        .await
        .unwrap();
    let contact = contact.to_string();
    let (resumed, ()) = tokio::join!(owner.resume(&app, &contact), async {
        until_blocked(&app).await;
        replying.commit().await.unwrap();
    });
    assert_eq!(resumed.status, 204);
    assert_eq!(only_contact(&app, &owner).await.1, None);
}

const OTHER_CONTACT: &str = "17850000000000077";

/// Two held comments: one of a contact whose pause ended, then one of a
/// contact who is still paused.
async fn one_resumed_one_paused(app: &TestApp, owner: &Owner) {
    human_reply(app, IG, "mid.human").await;
    comment(app, "c1", "link one").await;
    let (first, _) = only_contact(app, owner).await;
    assert_eq!(owner.resume(app, &first.to_string()).await.status, 204);
    app.advance(Duration::minutes(1));
    deliver(
        app,
        &fixtures::echo(IG, OTHER_CONTACT, "mid.human2", "Hi, it's me"),
    )
    .await;
    comment_by(app, OTHER_CONTACT, "c2", "link two").await;
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn the_list_can_show_only_contacts_paused_now_and_counts_them(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = Owner::new(&app, "portfolio", IG).await;
    live_automation(&app, &owner).await;
    one_resumed_one_paused(&app, &owner).await;
    // A second event of the same contact does not count twice.
    app.advance(Duration::minutes(1));
    comment_by(&app, OTHER_CONTACT, "c3", "link three").await;

    let all = owner.held(&app, "").await;
    assert_eq!(texts(&all), ["link three", "link two", "link one"]);
    assert_eq!(all["paused_contacts"], 1);

    // Filtered before it is paged, so a page is never short.
    let first = owner.held(&app, "?paused=true&limit=1").await;
    assert_eq!(texts(&first), ["link three"]);
    let cursor = first["next_cursor"].as_str().unwrap();
    let last = owner
        .held(&app, &format!("?paused=true&limit=1&cursor={cursor}"))
        .await;
    assert_eq!(texts(&last), ["link two"]);
    assert_eq!(last["next_cursor"], Value::Null);

    app.advance(Duration::hours(24));
    let none = owner.held(&app, "?paused=true").await;
    assert_eq!(none["events"], json!([]));
    assert_eq!(none["paused_contacts"], 0);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn clearing_spares_paused_contacts_and_never_reopens_a_comment(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = Owner::new(&app, "portfolio", IG).await;
    live_automation(&app, &owner).await;
    one_resumed_one_paused(&app, &owner).await;

    assert_eq!(clear(&app, &owner, &owner.cookie).await, 204);
    let page = owner.held(&app, "").await;
    assert_eq!(texts(&page), ["link two"]);
    // What left the list keeps no text.
    let expected = [("c1", ""), ("c2", "link two")].map(|(id, t)| (id.into(), t.into()));
    assert_eq!(stored(&app, &owner).await, expected);

    // Instagram delivers the cleared comment again: nothing starts, even
    // though its contact is no longer paused.
    comment(&app, "c1", "link one").await;
    assert_eq!((runs(&app, &owner).await, sends(&app)), (0, 0));
    assert_eq!(texts(&owner.held(&app, "").await), ["link two"]);
    // A new one does start a run.
    comment(&app, "c4", "link").await;
    assert_eq!(runs(&app, &owner).await, 1);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn only_the_owner_clears_an_accounts_held_events(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let a = Owner::new(&app, "portfolio", IG).await;
    let b = Owner::new(&app, "other-portfolio", OTHER_IG).await;
    live_automation(&app, &a).await;
    one_resumed_one_paused(&app, &a).await;

    assert_eq!(clear(&app, &a, &b.cookie).await, 404);
    assert_eq!(clear(&app, &a, "").await, 401);
    assert_eq!(clear(&app, &b, &b.cookie).await, 204);
    assert_eq!(b.held(&app, "").await["paused_contacts"], 0);
    assert_eq!(texts(&a.held(&app, "").await), ["link two", "link one"]);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn held_events_expire_after_30_days_unless_the_contact_is_paused(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let owner = Owner::new(&app, "portfolio", IG).await;
    live_automation(&app, &owner).await;
    one_resumed_one_paused(&app, &owner).await;
    // The second contact stays paused for 40 days.
    let mut tx = account::begin(&app.pool, owner.account).await.unwrap();
    sqlx::query("UPDATE contact SET paused_until = $1 WHERE paused_until > $2")
        .bind(app.clock_now() + Duration::days(40))
        .bind(app.clock_now())
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();

    app.advance(Duration::days(29));
    app.drain_jobs().await;
    // Sessions last 30 days: sign in again for the rest of the test.
    let owner = Owner::new(&app, "portfolio", IG).await;
    assert_eq!(texts(&owner.held(&app, "").await), ["link two", "link one"]);
    app.advance(Duration::days(1) + Duration::hours(1));
    app.drain_jobs().await;
    assert_eq!(texts(&owner.held(&app, "").await), ["link two"]);
    assert_eq!(stored(&app, &owner).await[0], ("c1".into(), String::new()));

    // Once the pause ends, the next cycle takes it too.
    app.advance(Duration::days(11));
    app.drain_jobs().await;
    assert_eq!(owner.held(&app, "").await["events"], json!([]));
}
