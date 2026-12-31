//! The installation's access key, asked for before anything else.

use chrono::Duration;
use dmchat_test_support::{TestApp, TestResponse, VERIFY_TOKEN};
use serde_json::json;
use sqlx::PgPool;

const KEY: &str = "synthetic-access-key-0123456789abcdef";
const OTHER: &str = "another-synthetic-key-0123456789abcdef";

async fn enter(app: &TestApp, key: &str) -> TestResponse {
    app.send_json("POST", "/api/access", "", &json!({ "key": key }))
        .await
}

fn asks_for_the_key(response: &TestResponse) -> bool {
    response.status == 401
        && !response.body.is_empty()
        && response.json() == json!({"code": "access_key_required"})
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn without_the_key_only_meta_and_the_health_check_get_in(pool: PgPool) {
    let app = TestApp::new(pool).await;
    // Signed in before the key existed: that alone no longer opens anything.
    let (session, account) = app.sign_in_account("a", "101").await;
    let app = app.with_access_key(KEY);
    let base = format!("/api/accounts/{account}");
    let id = uuid::Uuid::new_v4();
    for (method, uri) in [
        ("GET", "/api/accounts".to_owned()),
        ("GET", base.clone()),
        ("GET", format!("{base}/media")),
        ("GET", format!("{base}/automations")),
        ("POST", format!("{base}/automations")),
        ("GET", format!("{base}/automations/{id}")),
        ("PUT", format!("{base}/automations/{id}")),
        ("PATCH", format!("{base}/automations/{id}")),
        ("DELETE", format!("{base}/automations/{id}")),
        ("POST", format!("{base}/automations/{id}/activate")),
        ("POST", format!("{base}/automations/{id}/deactivate")),
        ("POST", format!("{base}/automations/{id}/reactivate")),
        ("GET", format!("{base}/automations/{id}/runs")),
        ("GET", format!("{base}/automations/{id}/runs/{id}")),
        ("GET", format!("{base}/settings")),
        ("PUT", format!("{base}/settings")),
        ("GET", format!("{base}/held-events")),
        ("DELETE", format!("{base}/held-events")),
        ("POST", format!("{base}/contacts/{id}/resume")),
    ] {
        for cookie in [
            session.clone(),
            format!("{session}; access={}", uuid::Uuid::new_v4()),
            format!("{session}; access={KEY}"),
        ] {
            let response = app.with_cookie(method, &uri, &cookie).await;
            assert!(
                asks_for_the_key(&response),
                "{method} {uri}: {}",
                response.status
            );
        }
    }

    assert_eq!(app.get("/healthz").await.text(), "ok");
    let handshake = format!(
        "/webhooks/instagram?hub.mode=subscribe&hub.verify_token={VERIFY_TOKEN}&hub.challenge=42"
    );
    assert_eq!(app.get(&handshake).await.text(), "42");
    let delivery = json!({"object": "instagram", "entry": []});
    assert_eq!(app.post_webhook(&delivery).await.status, 200);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn the_key_opens_a_browser_for_thirty_days(pool: PgPool) {
    let app = TestApp::new(pool).await.with_access_key(KEY);
    // Pasted keys often bring a line break.
    let entered = enter(&app, &format!(" {KEY}\n")).await;
    assert_eq!(entered.status, 204);
    let header = entered.headers["set-cookie"].to_str().unwrap();
    // Strict would not come back from Meta.
    for part in ["Secure", "HttpOnly", "SameSite=Lax", "Max-Age=2592000"] {
        assert!(header.contains(part), "{header}");
    }
    assert!(!header.contains(KEY));

    // Still signed out: the key says nothing about who it is.
    let access = entered.cookie("access");
    let accounts = async || app.with_cookie("GET", "/api/accounts", &access).await;
    let signed_out = accounts().await;
    assert_eq!(signed_out.status, 401);
    assert!(signed_out.body.is_empty());
    let start = app.with_cookie("GET", "/api/auth/start", &access).await;
    let location = start.headers["location"].to_str().unwrap();
    assert!(location.starts_with("https://www.facebook.com/"));

    app.advance(Duration::days(29));
    assert!(!asks_for_the_key(&accounts().await));
    app.advance(Duration::days(1));
    assert!(asks_for_the_key(&accounts().await), "it is not renewed");
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_wrong_key_opens_nothing(pool: PgPool) {
    let app = TestApp::new(pool).await.with_access_key(KEY);
    let almost = &KEY[..KEY.len() - 1];
    for key in ["", almost, OTHER, &KEY.to_uppercase()] {
        let response = enter(&app, key).await;
        assert_eq!(response.status, 401);
        assert!(response.body.is_empty());
        assert!(response.headers.get("set-cookie").is_none());
    }
    let huge = enter(&app, &"a".repeat(100_000)).await;
    assert_eq!(huge.status, 413);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn sign_in_without_the_key_leads_to_its_screen(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let (callback, oauth) = app.start_sign_in().await;
    // The key was asked for again between leaving for Meta and coming back.
    let app = app.with_access_key(KEY);
    for uri in ["/api/auth/start", &callback] {
        let response = app.with_cookie("GET", uri, &oauth).await;
        assert_eq!(response.status, 303);
        assert_eq!(response.headers["location"], "/");
        assert!(response.headers.get("set-cookie").is_none());
    }
    assert!(app.graph.calls().is_empty(), "Meta is not called");
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn signing_out_locks_this_browser_only(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let session = app.sign_in("a", &["101"]).await;
    let app = app.with_access_key(KEY);
    let mine = enter(&app, KEY).await.cookie("access");
    let other = enter(&app, KEY).await.cookie("access");
    let both = format!("{session}; {mine}");
    let open = app.with_cookie("GET", "/api/accounts", &both).await;
    assert_eq!(open.status, 200);

    let out = app.with_cookie("POST", "/api/auth/logout", &both).await;
    assert_eq!(out.status, 204);
    let cleared: Vec<_> = out.headers.get_all("set-cookie").iter().collect();
    assert_eq!(cleared.len(), 2);
    for cookie in cleared {
        assert!(cookie.to_str().unwrap().contains("Max-Age=0"));
    }
    // Copies of both cookies are worthless.
    let after = app.with_cookie("GET", "/api/accounts", &both).await;
    assert!(asks_for_the_key(&after));
    let after = format!("{session}; {other}");
    let after = app.with_cookie("GET", "/api/accounts", &after).await;
    assert_eq!(after.status, 401);
    assert!(after.body.is_empty(), "the other browser is still open");
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn signing_out_works_after_the_key_expired(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let session = app.sign_in("a", &["101"]).await;
    let app = app.with_access_key(KEY);
    let out = app.with_cookie("POST", "/api/auth/logout", &session).await;
    assert_eq!(out.status, 204);
    let access = enter(&app, KEY).await.cookie("access");
    let cookies = format!("{session}; {access}");
    let after = app.with_cookie("GET", "/api/accounts", &cookies).await;
    assert_eq!(after.status, 401);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn changing_the_key_locks_every_browser(pool: PgPool) {
    let app = TestApp::new(pool).await.with_access_key(KEY);
    let access = enter(&app, KEY).await.cookie("access");
    let app = app.with_access_key(OTHER);
    let old = app.with_cookie("GET", "/api/accounts", &access).await;
    assert!(asks_for_the_key(&old));
    assert_eq!(enter(&app, KEY).await.status, 401);
    assert_eq!(enter(&app, OTHER).await.status, 204);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn an_installation_without_a_key_has_nothing_to_enter(pool: PgPool) {
    let app = TestApp::new(pool).await;
    assert_eq!(enter(&app, KEY).await.status, 404);
    let accounts = app.get("/api/accounts").await;
    assert_eq!(accounts.status, 401);
    assert!(accounts.body.is_empty());
}
