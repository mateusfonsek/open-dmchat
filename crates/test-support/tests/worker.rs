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

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn system_claim_survives_enqueue_and_worker_finishes_account_job(pool: PgPool) {
    use dmchat_jobs::{JobStatus, NewJob, kind};
    let app = TestApp::new(pool).await;
    let id = app.seed_instagram_account(IG_ACCOUNT).await.account_id;
    let now = app.clock_now();
    // Claim the startup system job, then model a handler scheduling work
    // for a routed Account before completing its own claim.
    let parent = dmchat_jobs::claim(&app.pool, now, dmchat_worker::LEASE)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(parent.account_id, None);
    let mut tx = app.pool.begin().await.unwrap();
    let event = dmchat_db::raw_event::insert(
        &mut *tx,
        "instagram",
        &fixtures::comment(IG_ACCOUNT, "c1", "link"),
        now,
        1,
    )
    .await
    .unwrap();
    let child = NewJob::system(
        kind::PROCESS_RAW_EVENT,
        serde_json::json!({"raw_event_id":event}),
        now,
    );
    let child_id = dmchat_jobs::enqueue_for_account(&mut tx, id, child, now)
        .await
        .unwrap();
    dmchat_jobs::complete(&mut *tx, &parent, now).await.unwrap();
    tx.commit().await.unwrap();
    let handled = app.drain_jobs().await;
    // The delivery, then the comment it recorded for the Account.
    assert_eq!(handled.len(), 2);
    assert_eq!(handled[1].job.kind, kind::PROCESS_COMMENT);
    assert_eq!(handled[1].result, Ok(dmchat_worker::Outcome::Done));
    assert_eq!(handled[0].job.id, child_id);
    assert_eq!(handled[0].job.account_id, Some(id));
    assert_eq!(handled[0].result, Ok(dmchat_worker::Outcome::Done));
    assert_eq!(
        app.raw_events().await[0].status,
        dmchat_db::raw_event::RawEventStatus::Processed
    );
    let mut scoped = dmchat_db::account::begin(&app.pool, id).await.unwrap();
    assert_eq!(
        dmchat_jobs::find(&mut *scoped, child_id)
            .await
            .unwrap()
            .unwrap()
            .status,
        JobStatus::Done
    );
}
