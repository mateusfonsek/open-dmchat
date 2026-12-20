use chrono::{DateTime, Duration, Utc};
use serde_json::Value;
use sqlx::{FromRow, PgConnection, PgExecutor, PgPool};
use uuid::Uuid;

/// Attempts before a job is marked failed.
pub const MAX_ATTEMPTS: i32 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobStatus {
    Pending,
    Running,
    Done,
    Failed,
}

impl JobStatus {
    fn parse(value: &str) -> Self {
        match value {
            "pending" => JobStatus::Pending,
            "running" => JobStatus::Running,
            "done" => JobStatus::Done,
            "failed" => JobStatus::Failed,
            other => panic!("unknown job status {other:?}"),
        }
    }
}

/// A job to insert.
#[derive(Debug, Clone)]
pub struct NewJob {
    pub kind: String,
    pub payload: Value,
    pub account_id: Option<Uuid>,
    pub partition_key: Option<String>,
    pub run_at: DateTime<Utc>,
}

impl NewJob {
    /// A system job (no Account), runnable at `run_at`.
    pub fn system(kind: &str, payload: Value, run_at: DateTime<Utc>) -> Self {
        Self {
            kind: kind.to_owned(),
            payload,
            account_id: None,
            partition_key: None,
            run_at,
        }
    }

    pub fn account(mut self, account_id: Uuid) -> Self {
        self.account_id = Some(account_id);
        self
    }

    /// Jobs with the same partition key run one at a time, in insertion order.
    pub fn partition(mut self, key: impl Into<String>) -> Self {
        self.partition_key = Some(key.into());
        self
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Job {
    pub id: i64,
    pub kind: String,
    pub account_id: Option<Uuid>,
    pub partition_key: Option<String>,
    pub payload: Value,
    pub status: JobStatus,
    pub run_at: DateTime<Utc>,
    pub attempts: i32,
    pub max_attempts: i32,
    pub locked_until: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
}

#[derive(FromRow)]
struct Row {
    id: i64,
    kind: String,
    account_id: Option<Uuid>,
    partition_key: Option<String>,
    payload: Value,
    status: String,
    run_at: DateTime<Utc>,
    attempts: i32,
    max_attempts: i32,
    locked_until: Option<DateTime<Utc>>,
    last_error: Option<String>,
}

impl From<Row> for Job {
    fn from(r: Row) -> Self {
        Job {
            id: r.id,
            kind: r.kind,
            account_id: r.account_id,
            partition_key: r.partition_key,
            payload: r.payload,
            status: JobStatus::parse(&r.status),
            run_at: r.run_at,
            attempts: r.attempts,
            max_attempts: r.max_attempts,
            locked_until: r.locked_until,
            last_error: r.last_error,
        }
    }
}

const COLUMNS: &str = "id, kind, account_id, partition_key, payload, status, run_at, attempts, \
                       max_attempts, locked_until, last_error";

/// Inserts a job; usually inside the transaction that produced it.
pub async fn enqueue(
    conn: &mut PgConnection,
    job: NewJob,
    now: DateTime<Utc>,
) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "INSERT INTO job (kind, account_id, partition_key, payload, run_at, max_attempts, created_at, updated_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $7)
         RETURNING id",
    )
    .bind(&job.kind)
    .bind(job.account_id)
    .bind(&job.partition_key)
    .bind(&job.payload)
    .bind(job.run_at)
    .bind(MAX_ATTEMPTS)
    .bind(now)
    .fetch_one(conn)
    .await
}

/// Inserts a system job of `kind` unless one is already pending or running.
/// Used for singleton periodic jobs; safe to call from several workers.
pub async fn ensure_scheduled(pool: &PgPool, kind: &str, now: DateTime<Utc>) -> sqlx::Result<()> {
    let mut tx = pool.begin().await?;
    // Serialise concurrent callers on the kind.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(format!("ensure_scheduled:{kind}"))
        .execute(&mut *tx)
        .await?;
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM job
                         WHERE kind = $1 AND account_id IS NULL AND status IN ('pending', 'running'))",
    )
    .bind(kind)
    .fetch_one(&mut *tx)
    .await?;
    if !exists {
        enqueue(
            &mut tx,
            NewJob::system(kind, Value::Object(Default::default()), now),
            now,
        )
        .await?;
    }
    tx.commit().await
}

/// Claims the next ready job, leasing it until `now + lease`.
///
/// Ready means: pending with `run_at <= now`, or running with an expired
/// lease. A job is skipped while an older job of its partition is still
/// pending or running, so a partition is processed in id order. Concurrent
/// claimers never get the same job (`FOR UPDATE SKIP LOCKED`).
pub async fn claim(
    pool: &PgPool,
    now: DateTime<Utc>,
    lease: Duration,
) -> sqlx::Result<Option<Job>> {
    let row: Option<Row> = sqlx::query_as(&format!(
        "UPDATE job SET status = 'running', locked_until = $2, updated_at = $1
          WHERE id = (
                SELECT j.id FROM job j
                 WHERE ((j.status = 'pending' AND j.run_at <= $1)
                        OR (j.status = 'running' AND j.locked_until < $1))
                   AND (j.partition_key IS NULL OR NOT EXISTS (
                        SELECT 1 FROM job e
                         WHERE e.partition_key = j.partition_key
                           AND e.id < j.id
                           AND e.status IN ('pending', 'running')))
                 ORDER BY j.run_at, j.id
                 LIMIT 1
                 FOR UPDATE SKIP LOCKED)
          RETURNING {COLUMNS}"
    ))
    .bind(now)
    .bind(now + lease)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(Into::into))
}

/// Marks a claimed job as done.
pub async fn complete<'e>(
    executor: impl PgExecutor<'e>,
    job_id: i64,
    now: DateTime<Utc>,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE job SET status = 'done', locked_until = NULL, updated_at = $2 WHERE id = $1",
    )
    .bind(job_id)
    .bind(now)
    .execute(executor)
    .await?;
    Ok(())
}

/// Puts a claimed job back to run at `run_at` without consuming an attempt
/// (contact lock busy, or a periodic job's next run).
pub async fn reschedule<'e>(
    executor: impl PgExecutor<'e>,
    job_id: i64,
    run_at: DateTime<Utc>,
    now: DateTime<Utc>,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE job SET status = 'pending', run_at = $2, locked_until = NULL, updated_at = $3 WHERE id = $1",
    )
    .bind(job_id)
    .bind(run_at)
    .bind(now)
    .execute(executor)
    .await?;
    Ok(())
}

/// Records a failed attempt. The job is retried after [`backoff`] or, once it
/// has used `max_attempts`, marked failed. Returns the new status.
pub async fn fail<'e>(
    executor: impl PgExecutor<'e>,
    job: &Job,
    error: &str,
    now: DateTime<Utc>,
) -> sqlx::Result<JobStatus> {
    let attempts = job.attempts + 1;
    let (status, run_at) = if attempts >= job.max_attempts {
        (JobStatus::Failed, job.run_at)
    } else {
        (JobStatus::Pending, now + backoff(attempts))
    };
    sqlx::query(
        "UPDATE job SET status = $2, attempts = $3, run_at = $4, last_error = $5,
                        locked_until = NULL, updated_at = $6
          WHERE id = $1",
    )
    .bind(job.id)
    .bind(if status == JobStatus::Failed {
        "failed"
    } else {
        "pending"
    })
    .bind(attempts)
    .bind(run_at)
    .bind(error)
    .bind(now)
    .execute(executor)
    .await?;
    Ok(status)
}

pub async fn find<'e>(executor: impl PgExecutor<'e>, job_id: i64) -> sqlx::Result<Option<Job>> {
    let row: Option<Row> = sqlx::query_as(&format!("SELECT {COLUMNS} FROM job WHERE id = $1"))
        .bind(job_id)
        .fetch_optional(executor)
        .await?;
    Ok(row.map(Into::into))
}

/// Delay before retrying after the `attempts`-th failure: 10 s doubled per
/// attempt (10 s, 20 s, 40 s, 80 s, ...), capped at one hour.
pub fn backoff(attempts: i32) -> Duration {
    let exponent = attempts.clamp(1, 20) - 1;
    let seconds = 10_i64.saturating_mul(1_i64 << exponent);
    Duration::seconds(seconds.min(3600))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_doubles_and_is_capped() {
        let secs: Vec<_> = (1..=5).map(|a| backoff(a).num_seconds()).collect();
        assert_eq!(secs, [10, 20, 40, 80, 160]);
        assert_eq!(backoff(30).num_seconds(), 3600);
    }
}
