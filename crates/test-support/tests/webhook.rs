//! Webhook verification handshake and ingest (ADR-0009).

use dmchat_db::raw_event::RawEventStatus;
use dmchat_test_support::{TestApp, VERIFY_TOKEN, fixtures};
use sqlx::PgPool;

const IG_ACCOUNT: &str = "17840000000000001";

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn verify_handshake_echoes_the_challenge_with_the_right_token(pool: PgPool) {
    let app = TestApp::new(pool).await;

    let res = app
        .get(&format!(
            "/webhooks/instagram?hub.mode=subscribe&hub.verify_token={VERIFY_TOKEN}&hub.challenge=1158201444"
        ))
        .await;

    assert_eq!(res.status, 200);
    assert_eq!(res.text(), "1158201444");
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn verify_handshake_refuses_a_wrong_or_missing_token(pool: PgPool) {
    let app = TestApp::new(pool).await;

    for uri in [
        "/webhooks/instagram?hub.mode=subscribe&hub.verify_token=wrong&hub.challenge=42",
        "/webhooks/instagram?hub.mode=subscribe&hub.challenge=42",
        &format!(
            "/webhooks/instagram?hub.mode=unsubscribe&hub.verify_token={VERIFY_TOKEN}&hub.challenge=42"
        ),
    ] {
        let res = app.get(uri).await;
        assert_eq!(res.status, 403, "{uri}");
        assert!(!res.text().contains("42"), "{uri}");
    }
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_signed_webhook_is_stored_and_processed_by_the_worker(pool: PgPool) {
    let app = TestApp::new(pool).await;
    app.seed_instagram_account(IG_ACCOUNT).await;
    let payload = fixtures::comment(IG_ACCOUNT, "18000000000000001", "link");

    let res = app.post_webhook(&payload).await;

    assert_eq!(res.status, 200);
    let stored = app.raw_events().await;
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].payload, payload);
    assert_eq!(stored[0].status, RawEventStatus::Pending);

    let handled = app.drain_jobs().await;

    assert!(handled.iter().all(|h| h.result.is_ok()), "{handled:#?}");
    let stored = app.raw_events().await;
    assert_eq!(stored[0].status, RawEventStatus::Processed);
    assert_eq!(stored[0].processed_at, Some(app.clock_now()));
    assert!(app.graph.calls().is_empty(), "nothing is sent to Meta yet");
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn an_unsigned_or_wrongly_signed_webhook_is_rejected_and_not_stored(pool: PgPool) {
    let app = TestApp::new(pool).await;
    app.seed_instagram_account(IG_ACCOUNT).await;
    let body =
        serde_json::to_vec(&fixtures::comment(IG_ACCOUNT, "18000000000000001", "link")).unwrap();
    let other_secret = dmchat_channel_instagram::signature::sign(b"not-the-app-secret", &body);
    let tampered = TestApp::sign(b"{\"object\":\"instagram\",\"entry\":[]}");

    for signature in [
        None,
        Some("sha256=deadbeef"),
        Some("garbage"),
        Some(&*other_secret),
        Some(&*tampered),
    ] {
        let res = app.post_webhook_raw(body.clone(), signature).await;
        assert_eq!(res.status, 401, "{signature:?}");
    }

    assert!(app.raw_events().await.is_empty());
    let process_jobs: i64 =
        sqlx::query_scalar("SELECT count(*) FROM job WHERE kind = 'process_raw_event'")
            .fetch_one(&app.pool)
            .await
            .unwrap();
    assert_eq!(process_jobs, 0);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn events_for_an_unknown_instagram_account_are_stored_and_dropped(pool: PgPool) {
    let app = TestApp::new(pool).await;
    app.seed_instagram_account(IG_ACCOUNT).await;

    let res = app
        .post_webhook(&fixtures::comment(
            "17849999999999999",
            "18000000000000002",
            "link",
        ))
        .await;
    app.drain_jobs().await;

    assert_eq!(res.status, 200);
    let stored = app.raw_events().await;
    assert_eq!(stored.len(), 1, "the delivery is kept for debugging");
    assert_eq!(stored[0].status, RawEventStatus::Dropped);
    assert!(app.graph.calls().is_empty());
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn events_for_a_disconnected_account_are_stored_and_dropped(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let account = app.seed_instagram_account(IG_ACCOUNT).await;
    app.disconnect_account(account.account_id).await;

    app.post_webhook(&fixtures::comment(IG_ACCOUNT, "18000000000000003", "link"))
        .await;
    app.drain_jobs().await;

    assert_eq!(app.raw_events().await[0].status, RawEventStatus::Dropped);
    assert!(app.graph.calls().is_empty());
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_batch_with_one_known_account_is_processed(pool: PgPool) {
    let app = TestApp::new(pool).await;
    app.seed_instagram_account(IG_ACCOUNT).await;

    app.post_webhook(&fixtures::delivery(vec![
        fixtures::comment_entry("17849999999999999", "18000000000000004", "link"),
        fixtures::comment_entry(IG_ACCOUNT, "18000000000000005", "link"),
    ]))
    .await;
    app.drain_jobs().await;

    assert_eq!(app.raw_events().await[0].status, RawEventStatus::Processed);
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_signed_body_that_is_not_json_is_rejected_and_not_stored(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let body = b"not json".to_vec();
    let signature = TestApp::sign(&body);

    let res = app.post_webhook_raw(body, Some(&signature)).await;

    assert_eq!(res.status, 400);
    assert!(app.raw_events().await.is_empty());
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_malformed_entry_does_not_drop_its_valid_siblings(pool: PgPool) {
    let app = TestApp::new(pool).await;
    app.seed_instagram_account(IG_ACCOUNT).await;

    let res = app
        .post_webhook(&fixtures::delivery(vec![
            fixtures::comment_entry(IG_ACCOUNT, "18000000000000006", "link"),
            serde_json::json!({ "time": 1, "changes": [] }),
        ]))
        .await;
    app.drain_jobs().await;

    assert_eq!(res.status, 200);
    assert_eq!(app.raw_events().await[0].status, RawEventStatus::Processed);
}
