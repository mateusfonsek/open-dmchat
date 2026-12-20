//! Raw events are kept for 30 days, then purged by the periodic purge job.

use chrono::Duration;
use dmchat_test_support::{TestApp, fixtures};
use sqlx::PgPool;

const IG_ACCOUNT: &str = "17840000000000001";

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn raw_events_older_than_30_days_are_purged_by_a_job(pool: PgPool) {
    let app = TestApp::new(pool).await;
    app.seed_instagram_account(IG_ACCOUNT).await;

    app.post_webhook(&fixtures::comment(IG_ACCOUNT, "18000000000000001", "old"))
        .await;
    app.drain_jobs().await;
    app.advance(Duration::days(20));
    app.post_webhook(&fixtures::comment(
        IG_ACCOUNT,
        "18000000000000002",
        "recent",
    ))
    .await;
    app.drain_jobs().await;
    assert_eq!(app.raw_events().await.len(), 2);

    // Day 30 + 1 hour: the first delivery is past retention, the second is not.
    app.advance(Duration::days(10) + Duration::hours(1));
    let handled = app.drain_jobs().await;

    assert!(handled.iter().any(|h| h.job.kind == "purge"));
    let remaining = app.raw_events().await;
    assert_eq!(remaining.len(), 1);
    assert_eq!(
        remaining[0].payload["entry"][0]["changes"][0]["value"]["text"],
        "recent"
    );
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn the_purge_job_keeps_running_every_hour(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let purges = |handled: &[dmchat_worker::Handled]| {
        handled.iter().filter(|h| h.job.kind == "purge").count()
    };

    assert_eq!(purges(&app.drain_jobs().await), 1);
    assert_eq!(purges(&app.drain_jobs().await), 0, "not due again yet");
    app.advance(Duration::hours(1));
    assert_eq!(purges(&app.drain_jobs().await), 1);

    // Restarting the worker does not schedule a second purge job.
    dmchat_worker::schedule_system_jobs(&app.worker_context())
        .await
        .unwrap();
    app.advance(Duration::hours(1));
    assert_eq!(purges(&app.drain_jobs().await), 1);
}
