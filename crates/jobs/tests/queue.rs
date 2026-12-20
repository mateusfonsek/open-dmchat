//! The job queue against a real Postgres (ADR-0004).

use chrono::{DateTime, Duration, TimeZone, Utc};
use dmchat_jobs::{
    JobStatus, MAX_ATTEMPTS, NewJob, backoff, claim, complete, enqueue, fail, find, reschedule,
};
use serde_json::json;
use sqlx::PgPool;

const LEASE: Duration = Duration::minutes(5);

fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2030, 1, 1, 0, 0, 0).unwrap()
}

async fn add(pool: &PgPool, job: NewJob) -> i64 {
    let mut conn = pool.acquire().await.unwrap();
    enqueue(&mut conn, job, t0()).await.unwrap()
}

fn job(run_at: DateTime<Utc>) -> NewJob {
    NewJob::system("test", json!({}), run_at)
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn claims_ready_jobs_oldest_first_and_not_future_ones(pool: PgPool) {
    let later = add(&pool, job(t0() + Duration::seconds(30))).await;
    let first = add(&pool, job(t0())).await;
    let second = add(&pool, job(t0())).await;

    assert_eq!(claim(&pool, t0(), LEASE).await.unwrap().unwrap().id, first);
    assert_eq!(claim(&pool, t0(), LEASE).await.unwrap().unwrap().id, second);
    assert!(claim(&pool, t0(), LEASE).await.unwrap().is_none());
    assert_eq!(
        claim(&pool, t0() + Duration::seconds(30), LEASE)
            .await
            .unwrap()
            .unwrap()
            .id,
        later
    );
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn concurrent_claimers_skip_locked_rows(pool: PgPool) {
    let first = add(&pool, job(t0())).await;
    let second = add(&pool, job(t0())).await;

    // Another transaction holds the first row.
    let mut other = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM job WHERE id = $1 FOR UPDATE")
        .bind(first)
        .execute(&mut *other)
        .await
        .unwrap();

    assert_eq!(claim(&pool, t0(), LEASE).await.unwrap().unwrap().id, second);
    other.rollback().await.unwrap();
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_claimed_job_is_leased_until_it_expires(pool: PgPool) {
    let id = add(&pool, job(t0())).await;
    claim(&pool, t0(), LEASE).await.unwrap().unwrap();

    assert!(claim(&pool, t0() + LEASE, LEASE).await.unwrap().is_none());
    let reclaimed = claim(&pool, t0() + LEASE + Duration::seconds(1), LEASE)
        .await
        .unwrap();
    assert_eq!(
        reclaimed.unwrap().id,
        id,
        "a crashed worker's job is taken over"
    );
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn completed_jobs_are_not_claimed_again(pool: PgPool) {
    let id = add(&pool, job(t0())).await;
    claim(&pool, t0(), LEASE).await.unwrap().unwrap();
    complete(&pool, id, t0()).await.unwrap();

    assert_eq!(
        find(&pool, id).await.unwrap().unwrap().status,
        JobStatus::Done
    );
    assert!(
        claim(&pool, t0() + Duration::days(1), LEASE)
            .await
            .unwrap()
            .is_none()
    );
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn failures_retry_with_exponential_backoff_then_fail(pool: PgPool) {
    let id = add(&pool, job(t0())).await;
    let mut now = t0();

    for attempt in 1..MAX_ATTEMPTS {
        let claimed = claim(&pool, now, LEASE).await.unwrap().expect("job is due");
        assert_eq!(
            fail(&pool, &claimed, "boom", now).await.unwrap(),
            JobStatus::Pending
        );
        let retry_at = now + backoff(attempt);
        assert!(
            claim(&pool, retry_at - Duration::seconds(1), LEASE)
                .await
                .unwrap()
                .is_none()
        );
        now = retry_at;
    }
    let last = claim(&pool, now, LEASE).await.unwrap().unwrap();
    assert_eq!(
        fail(&pool, &last, "boom", now).await.unwrap(),
        JobStatus::Failed
    );

    let stored = find(&pool, id).await.unwrap().unwrap();
    assert_eq!(stored.status, JobStatus::Failed);
    assert_eq!(stored.attempts, MAX_ATTEMPTS);
    assert_eq!(stored.last_error.as_deref(), Some("boom"));
    assert!(
        claim(&pool, now + Duration::days(1), LEASE)
            .await
            .unwrap()
            .is_none()
    );
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn reschedule_does_not_consume_an_attempt(pool: PgPool) {
    let id = add(&pool, job(t0())).await;
    claim(&pool, t0(), LEASE).await.unwrap().unwrap();
    reschedule(&pool, id, t0() + Duration::seconds(5), t0())
        .await
        .unwrap();

    let stored = find(&pool, id).await.unwrap().unwrap();
    assert_eq!((stored.status, stored.attempts), (JobStatus::Pending, 0));
    assert!(claim(&pool, t0(), LEASE).await.unwrap().is_none());
    assert!(
        claim(&pool, t0() + Duration::seconds(5), LEASE)
            .await
            .unwrap()
            .is_some()
    );
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn a_partition_runs_one_job_at_a_time_in_order(pool: PgPool) {
    let a1 = add(&pool, job(t0()).partition("contact:a")).await;
    let a2 = add(&pool, job(t0()).partition("contact:a")).await;
    let b1 = add(&pool, job(t0()).partition("contact:b")).await;

    let first = claim(&pool, t0(), LEASE).await.unwrap().unwrap();
    assert_eq!(first.id, a1);
    // a2 waits for a1; the other partition is not blocked.
    assert_eq!(claim(&pool, t0(), LEASE).await.unwrap().unwrap().id, b1);
    assert!(claim(&pool, t0(), LEASE).await.unwrap().is_none());

    // Even when a1 is pushed back, a2 never overtakes it.
    reschedule(&pool, a1, t0() + Duration::seconds(10), t0())
        .await
        .unwrap();
    assert!(
        claim(&pool, t0() + Duration::seconds(5), LEASE)
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        claim(&pool, t0() + Duration::seconds(10), LEASE)
            .await
            .unwrap()
            .unwrap()
            .id,
        a1
    );
    complete(&pool, a1, t0()).await.unwrap();
    assert_eq!(
        claim(&pool, t0() + Duration::seconds(10), LEASE)
            .await
            .unwrap()
            .unwrap()
            .id,
        a2
    );
}

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn the_partition_lock_is_held_until_the_transaction_ends(pool: PgPool) {
    let key = dmchat_jobs::contact_partition_key(uuid::Uuid::new_v4(), uuid::Uuid::new_v4());
    let mut holder = pool.begin().await.unwrap();
    let mut other = pool.begin().await.unwrap();

    assert!(
        dmchat_jobs::try_lock_partition(&mut holder, &key)
            .await
            .unwrap()
    );
    assert!(
        !dmchat_jobs::try_lock_partition(&mut other, &key)
            .await
            .unwrap()
    );
    assert!(
        dmchat_jobs::try_lock_partition(&mut other, "contact:another")
            .await
            .unwrap()
    );

    holder.commit().await.unwrap();
    other.rollback().await.unwrap();
    let mut next = pool.begin().await.unwrap();
    assert!(
        dmchat_jobs::try_lock_partition(&mut next, &key)
            .await
            .unwrap()
    );
}
