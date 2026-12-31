//! What browsers may do with the API.

use axum::{body::Body, http::Request};
use dmchat_test_support::TestApp;
use sqlx::PgPool;

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn changes_asked_for_by_another_origin_are_refused(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let (cookie, account) = app.sign_in_account("a", "101").await;
    let send = async |method: &str, headers: &[(&str, &str)]| {
        let mut request = Request::builder()
            .method(method)
            .uri(format!("/api/accounts/{account}/held-events"))
            .header("host", "app.example.com")
            .header("cookie", &cookie);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        app.request(request.body(Body::empty()).unwrap())
            .await
            .status
    };
    let own = ("origin", "https://app.example.com");
    for foreign in [
        &[("sec-fetch-site", "same-site")][..],
        &[("sec-fetch-site", "cross-site")],
        &[("sec-fetch-site", "same-site"), own],
        &[("origin", "https://blog.example.com")],
        &[("origin", "https://app.example.com.attacker.example")],
        &[("origin", "null")],
    ] {
        assert_eq!(send("DELETE", foreign).await, 403, "{foreign:?}");
        assert_eq!(send("GET", foreign).await, 200, "reading changes nothing");
    }
    for allowed in [
        &[("sec-fetch-site", "same-origin")][..],
        &[("sec-fetch-site", "none")],
        &[own],
        &[],
    ] {
        assert_eq!(send("DELETE", allowed).await, 204, "{allowed:?}");
    }
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn every_answer_carries_the_browser_protections(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let locked = TestApp::new(app.migrator.clone())
        .await
        .with_access_key("synthetic-access-key-0123456789abcdef");
    for response in [
        app.get("/api/accounts").await,
        app.get("/api/auth/start").await,
        locked.get("/api/accounts").await,
        locked.get("/api/auth/start").await,
    ] {
        for (name, value) in [
            ("cache-control", "no-store"),
            ("referrer-policy", "no-referrer"),
            ("x-content-type-options", "nosniff"),
            ("x-frame-options", "DENY"),
            (
                "content-security-policy",
                "default-src 'none'; frame-ancestors 'none'",
            ),
        ] {
            assert_eq!(response.headers[name], value, "{name}");
        }
    }
}
