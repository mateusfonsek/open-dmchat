use chrono::Duration;
use dmchat_channel_instagram::graph::GraphMethod::{Get, Post};
use dmchat_db::{account, token::TokenKey};
use dmchat_test_support::{TestApp, fixtures};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

async fn list(app: &TestApp, cookie: &str) -> Value {
    let response = app.with_cookie("GET", "/api/accounts", cookie).await;
    assert_eq!(response.status, 200);
    assert!(!response.text().contains("synthetic-grant"));
    response.json()
}

fn path(account: &Value) -> String {
    format!("/api/accounts/{}", account["id"].as_str().unwrap())
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn subscribes_every_page_and_keeps_credentials_server_side(pool: PgPool) {
    let app = TestApp::new(pool).await;
    app.graph
        .respond(
            Get,
            "/me/assigned_instagram_accounts",
            json!({
                "data":[{"id":"101","username":"sample_101"}],
                "paging":{"next":"https://example.com/ignored","cursors":{"after":"cursor"}}
            }),
        )
        .respond(Get, "/101", json!({"username":"sample_101"}))
        .respond(Post, "/101/subscribed_apps", json!({"success":true}));
    let cookie = app.sign_in("portfolio", &["102"]).await;
    let digest: Vec<u8> = sqlx::query_scalar("SELECT id_hash FROM session")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    let id = cookie.strip_prefix("session=").unwrap();
    let expected: Vec<u8> = sqlx::query_scalar("SELECT sha256($1)")
        .bind(id.as_bytes())
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(digest, expected);
    let accounts = list(&app, &cookie).await;
    assert_eq!(accounts.as_array().unwrap().len(), 2);
    assert_eq!(accounts[1]["picture"], "https://example.com/102.jpg");
    assert!(
        app.graph.calls_to(Get, "/me/assigned_instagram_accounts")[1]
            .query
            .contains(&("after".into(), "cursor".into()))
    );
    for a in accounts.as_array().unwrap() {
        let detail = app.with_cookie("GET", &path(a), &cookie).await;
        assert_eq!(&detail.json(), a);
        let id = a["username"]
            .as_str()
            .unwrap()
            .strip_prefix("sample_")
            .unwrap();
        let calls = app.graph.calls_to(Post, &format!("/{id}/subscribed_apps"));
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].access_token, "synthetic-grant");
        assert_eq!(
            calls[0].query,
            [(
                "subscribed_fields".into(),
                "comments,messages,messaging_postbacks,messaging_referral,messaging_seen".into()
            )]
        );
    }
    let bytes: Vec<u8> = sqlx::query_scalar("SELECT encrypted_token FROM business_connection")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("synthetic-grant"));
    let key = TokenKey::new([42; 32]);
    assert_eq!(key.decrypt("portfolio", &bytes).unwrap(), "synthetic-grant");
    assert!(key.decrypt("other", &bytes).is_err());
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn reuses_accounts_disconnects_omissions_and_respects_latest_business(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let first = app.sign_in("a", &["101", "102"]).await;
    let original = list(&app, &first).await;
    let second = app.sign_in("a", &["101"]).await;
    assert_eq!(list(&app, &second).await, json!([original[0]]));
    let current = list(&app, &first).await;
    assert_eq!(current[1]["disconnected"], true);
    assert_eq!(current[1]["id"], original[1]["id"]);
    assert_eq!(app.graph.calls_to(Post, "/101/subscribed_apps").len(), 2);
    let latest = app.sign_in("b", &["102"]).await;
    assert_eq!(list(&app, &first).await, json!([original[0]]));
    assert_eq!(
        app.with_cookie("GET", &path(&original[1]), &first)
            .await
            .status,
        404
    );
    app.sign_in("a", &[]).await;
    assert_eq!(list(&app, &latest).await, json!([original[1]]));
    sqlx::query("UPDATE business_connection SET status='broken' WHERE client_business_id='b'")
        .execute(&app.pool)
        .await
        .unwrap();
    assert_eq!(list(&app, &latest).await[0]["disconnected"], true);
    app.post_webhook(&fixtures::comment("102", "c1", "link"))
        .await;
    app.drain_jobs().await;
    assert_eq!(
        app.raw_events().await[0].status,
        dmchat_db::raw_event::RawEventStatus::Dropped
    );
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn session_isolation_logout_and_expiry(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let a = app.sign_in("a", &["101"]).await;
    let b = app.sign_in("b", &["102"]).await;
    let before = list(&app, &b).await;
    let uri = path(&before[0]);
    assert_eq!(app.get(&uri).await.status, 401);
    assert_eq!(app.with_cookie("GET", &uri, &a).await.status, 404);
    assert_eq!(app.with_cookie("DELETE", &uri, &a).await.status, 405);
    assert_eq!(list(&app, &a).await.as_array().unwrap().len(), 1);
    assert_eq!(
        app.with_cookie("POST", "/api/auth/logout", &a).await.status,
        204
    );
    assert_eq!(
        app.with_cookie("GET", "/api/accounts", &a).await.status,
        401
    );
    assert_eq!(list(&app, &b).await, before);
    app.advance(Duration::days(30));
    assert_eq!(app.with_cookie("GET", &uri, &b).await.status, 401);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn rejects_missing_tampered_foreign_and_expired_state_before_exchange(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let (uri, cookie) = app.start_sign_in().await;
    let (_, other) = app.start_sign_in().await;
    assert_eq!(app.get(&uri).await.status, 400);
    assert_eq!(app.with_cookie("GET", &uri, &other).await.status, 400);
    assert_eq!(
        app.with_cookie("GET", &format!("{uri}00"), &cookie)
            .await
            .status,
        400
    );
    app.advance(Duration::minutes(10));
    assert_eq!(app.with_cookie("GET", &uri, &cookie).await.status, 400);
    assert!(app.graph.calls().is_empty());
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn rls_filters_unqualified_reads_and_writes(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let a = app.seed_instagram_account("101").await.account_id;
    let b = app.seed_instagram_account("102").await.account_id;
    for id in [a, b] {
        let mut tx = account::begin(&app.pool, id).await.unwrap();
        dmchat_jobs::enqueue(
            &mut tx,
            dmchat_jobs::NewJob::system("sample", json!({}), app.clock_now()).account(id),
            app.clock_now(),
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
    }
    let mut tx = account::begin(&app.pool, a).await.unwrap();
    for query in [
        "SELECT id FROM account",
        "SELECT account_id FROM channel_account",
        "SELECT account_id FROM job",
    ] {
        assert_eq!(
            sqlx::query_scalar::<_, Uuid>(query)
                .fetch_all(&mut *tx)
                .await
                .unwrap(),
            [a]
        );
    }
    assert_eq!(
        sqlx::query("UPDATE account SET status='disconnected' WHERE id=$1")
            .bind(b)
            .execute(&mut *tx)
            .await
            .unwrap()
            .rows_affected(),
        0
    );
    assert!(
        sqlx::query("UPDATE job SET account_id=$1")
            .bind(b)
            .execute(&mut *tx)
            .await
            .is_err()
    );
    tx.rollback().await.unwrap();
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn failed_subscription_does_not_replace_the_grant_or_leak_errors(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let original = app.sign_in("a", &["101"]).await;
    let before = list(&app, &original).await;
    app.graph
        .respond(
            Get,
            "/oauth/access_token",
            json!({"access_token":"sensitive-value"}),
        )
        .respond(Get, "/me", json!({"client_business_id":"a"}))
        .respond(
            Get,
            "/me/assigned_instagram_accounts",
            json!({"data":[{"id":"102","username":"sample_102"}]}),
        )
        .respond(Get, "/102", json!({"username":"sample_102"}))
        .fail(
            Post,
            "/102/subscribed_apps",
            dmchat_test_support::graph_error(10, None),
        );
    let (uri, cookie) = app.start_sign_in().await;
    let response = app
        .with_cookie("GET", &uri, &format!("{cookie}; {original}"))
        .await;
    assert_eq!(response.headers["location"], "/?signin=failed");
    assert!(!format!("{response:?}").contains("sensitive-value"));
    assert_eq!(list(&app, &original).await, before);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_session_lasts_while_it_is_used(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let a = app.sign_in("a", &["101"]).await;
    let open = async || app.with_cookie("GET", "/api/accounts", &a).await;
    // Renewed at most once a day: opening it again right away writes nothing.
    assert!(open().await.headers.get("set-cookie").is_none());

    // Opened every 20 days, it outlives the 30 days of a single period.
    for _ in 0..2 {
        app.advance(Duration::days(20));
        let used = open().await;
        assert_eq!(used.status, 200);
        assert_eq!(used.cookie("session"), a, "the same session goes on");
        let cookie = used.headers["set-cookie"].to_str().unwrap();
        for part in ["Max-Age=2592000", "HttpOnly", "SameSite=Lax"] {
            assert!(cookie.contains(part), "{cookie}");
        }
    }

    // Left alone for 30 days it ends, and using it does not bring it back.
    app.advance(Duration::days(30));
    for _ in 0..2 {
        let expired = open().await;
        assert_eq!(expired.status, 401);
        assert!(expired.headers.get("set-cookie").is_none());
    }
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_session_ends_ninety_days_after_the_sign_in(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let a = app.sign_in("a", &["101"]).await;
    let open = async || app.with_cookie("GET", "/api/accounts", &a).await;
    for day in 1..90 {
        app.advance(Duration::days(1));
        let used = open().await;
        assert_eq!(used.status, 200, "day {day}");
        // The cookie never outlives the session.
        if let Some(cookie) = used.headers.get("set-cookie") {
            let cookie = cookie.to_str().unwrap();
            let age = cookie.split("Max-Age=").nth(1).unwrap();
            let age: i64 = age.split(';').next().unwrap().parse().unwrap();
            assert!(age <= Duration::days(90 - day).num_seconds(), "{cookie}");
        }
    }
    app.advance(Duration::days(1));
    assert_eq!(open().await.status, 401);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn signing_out_ends_a_renewed_session(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let a = app.sign_in("a", &["101"]).await;
    app.advance(Duration::days(20));
    list(&app, &a).await;
    app.with_cookie("POST", "/api/auth/logout", &a).await;
    let after = app.with_cookie("GET", "/api/accounts", &a).await;
    assert_eq!(after.status, 401);
    assert!(after.headers.get("set-cookie").is_none());
}
