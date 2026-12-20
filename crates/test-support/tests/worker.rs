//! Worker loop behaviour.

use std::time::Duration;

use dmchat_test_support::{TestApp, fixtures};
use sqlx::PgPool;

const IG_ACCOUNT: &str = "17840000000000001";

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn shutdown_is_honoured_even_with_a_backlog(pool: PgPool) {
    let app = TestApp::new(pool).await;
    app.seed_instagram_account(IG_ACCOUNT).await;
    for i in 0..5 {
        app.post_webhook(&fixtures::comment(
            IG_ACCOUNT,
            &format!("1800000000000001{i}"),
            "link",
        ))
        .await;
    }

    // Shutdown already requested: the loop must return instead of working
    // through the queue.
    let run = dmchat_worker::run(app.worker_context(), Duration::from_secs(60), async {});
    tokio::time::timeout(Duration::from_secs(5), run)
        .await
        .expect("worker stopped")
        .unwrap();

    let pending: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM job WHERE kind = 'process_raw_event' AND status = 'pending'",
    )
    .fetch_one(&app.pool)
    .await
    .unwrap();
    assert_eq!(pending, 5);
}
