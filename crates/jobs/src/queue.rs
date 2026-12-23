use chrono::{DateTime, Duration, Utc};
use serde_json::Value;
use sqlx::{Connection, FromRow, PgConnection, PgExecutor, PgPool, Postgres, Transaction};
use uuid::Uuid;

/// Attempts before a job is marked failed.
pub const MAX_ATTEMPTS: i32 = 5;

/// Error of a state change on a claimed job.
#[derive(Debug, thiserror::Error)]
pub enum JobError {
    /// The lease expired and another worker claimed (or finished) the job.
    /// The caller must roll back whatever it did for this job.
    #[error("job {0} is no longer claimed by this worker")]
    LostClaim(i64),
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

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
    /// Token of the current claim; required by every state change.
    pub claim_id: Option<Uuid>,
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
    claim_id: Option<Uuid>,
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
            claim_id: r.claim_id,
            last_error: r.last_error,
        }
    }
}

const COLUMNS: &str = "id, kind, account_id, partition_key, payload, status, run_at, attempts, \
                       max_attempts, locked_until, claim_id, last_error";

/// Inserts a job inside the transaction that produced it.
///
/// For a partitioned job, concurrent enqueuers of the same partition are
/// serialised until commit, so job ids follow commit order and a partition is
/// claimed in arrival order (ADR-0004). Other partitions are not blocked.
pub async fn enqueue(
    tx: &mut Transaction<'_, Postgres>,
    job: NewJob,
    now: DateTime<Utc>,
) -> sqlx::Result<i64> {
    if let Some(key) = &job.partition_key {
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
            .bind(format!("enqueue:{key}"))
            .execute(&mut **tx)
            .await?;
    }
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
    .fetch_one(&mut **tx)
    .await
}

/// System handlers can fan out to an Account inside their existing transaction.
/// Limit visibility to the destination during enqueue, then restore system
/// scope before completing the parent claim. Errors roll back the savepoint.
pub async fn enqueue_for_account(
    conn: &mut PgConnection,
    account_id: Uuid,
    job: NewJob,
    now: DateTime<Utc>,
) -> sqlx::Result<i64> {
    let mut tx = conn.begin().await?;
    sqlx::query(
        "SELECT set_config('app.account_id',$1,true)
                 WHERE nullif(current_setting('app.account_id',true),'') IS NULL",
    )
    .bind(account_id.to_string())
    .fetch_one(&mut *tx)
    .await?;
    let id = enqueue(&mut tx, job.account(account_id), now).await?;
    sqlx::query("SET LOCAL app.account_id = ''")
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(id)
}

/// Inserts a system job of `kind`, due at `run_at`, unless one is already
/// pending or running. Used for singleton periodic jobs; safe to call from
/// several workers.
pub async fn ensure_scheduled(
    pool: &PgPool,
    kind: &str,
    run_at: DateTime<Utc>,
    now: DateTime<Utc>,
) -> sqlx::Result<()> {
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
            NewJob::system(kind, Value::Object(Default::default()), run_at),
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
/// claimers never get the same job (`FOR UPDATE SKIP LOCKED`). Every claim
/// gets a fresh `claim_id`; the state changes below require it.
pub async fn claim(
    pool: &PgPool,
    now: DateTime<Utc>,
    lease: Duration,
) -> sqlx::Result<Option<Job>> {
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL app.queue_claim = 'on'")
        .execute(&mut *tx)
        .await?;
    // System claim only. A new sign-in restores the grant, so paused sends
    // become eligible immediately without polling jobs or charging attempts.
    // Sends also wait out pacing, account throttling and app-wide throttling.
    sqlx::query("SET LOCAL app.identity_system = 'on'")
        .execute(&mut *tx)
        .await?;
    let row: Option<Row> = sqlx::query_as(&format!(
        "UPDATE job SET status = 'running', locked_until = $2, claim_id = gen_random_uuid(),
                        updated_at = $1
          WHERE id = (
                SELECT j.id FROM job j
                 WHERE ((j.status = 'pending' AND j.run_at <= $1)
                        OR (j.status = 'running' AND j.locked_until < $1))
                   AND (j.kind <> 'send_outbound' OR j.status = 'running' OR NOT EXISTS (
                        SELECT 1 FROM channel_account c
                        JOIN business_connection b ON b.id = c.business_connection_id
                        WHERE c.account_id = j.account_id AND (b.status = 'broken' OR c.next_send_at > $1))
                        AND NOT EXISTS (SELECT 1 FROM app_throttle t WHERE t.resume_at > $1))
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
    .fetch_optional(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(row.map(Into::into))
}

/// Check and hold the lease through a separate reservation commit.
pub async fn lock_claim(conn: &mut PgConnection, job: &Job) -> Result<(), JobError> {
    sqlx::query("SELECT id FROM job WHERE id=$1 AND claim_id=$2 FOR UPDATE")
        .bind(job.id)
        .bind(job.claim_id)
        .fetch_optional(conn)
        .await?
        .ok_or(JobError::LostClaim(job.id))?;
    Ok(())
}

/// Applies a state change to a claimed job, only if `job` still holds the
/// claim (running, same `claim_id`). Zero rows means the claim was lost.
async fn transition<'e>(
    executor: impl PgExecutor<'e>,
    job: &Job,
    set: &str,
    bind: impl FnOnce(
        sqlx::query::Query<'_, Postgres, sqlx::postgres::PgArguments>,
    ) -> sqlx::query::Query<'_, Postgres, sqlx::postgres::PgArguments>,
) -> Result<(), JobError> {
    let sql = format!(
        "UPDATE job SET {set}, locked_until = NULL, claim_id = NULL
          WHERE id = $1 AND status = 'running' AND claim_id = $2"
    );
    let query = sqlx::query(&sql).bind(job.id).bind(job.claim_id);
    let result = bind(query).execute(executor).await?;
    if result.rows_affected() == 0 {
        return Err(JobError::LostClaim(job.id));
    }
    Ok(())
}

/// Marks a claimed job as done. Run it in the transaction holding the job's
/// effects, so a lost claim rolls them back.
pub async fn complete<'e>(
    executor: impl PgExecutor<'e>,
    job: &Job,
    now: DateTime<Utc>,
) -> Result<(), JobError> {
    transition(executor, job, "status = 'done', updated_at = $3", |q| {
        q.bind(now)
    })
    .await
}

/// A periodic job finished a cycle successfully: run it again at `run_at`
/// with a fresh retry budget.
pub async fn run_again_at<'e>(
    executor: impl PgExecutor<'e>,
    job: &Job,
    run_at: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Result<(), JobError> {
    transition(
        executor,
        job,
        "status = 'pending', run_at = $3, attempts = 0, last_error = NULL, updated_at = $4",
        |q| q.bind(run_at).bind(now),
    )
    .await
}

/// Puts a claimed job back to run at `run_at` without consuming an attempt
/// (e.g. contact lock busy).
pub async fn reschedule<'e>(
    executor: impl PgExecutor<'e>,
    job: &Job,
    run_at: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Result<(), JobError> {
    transition(
        executor,
        job,
        "status = 'pending', run_at = $3, updated_at = $4",
        |q| q.bind(run_at).bind(now),
    )
    .await
}

/// Records a failed attempt. The job is retried after [`backoff`] or, once it
/// has used `max_attempts`, marked failed. Returns the new status.
pub async fn fail<'e>(
    executor: impl PgExecutor<'e>,
    job: &Job,
    error: &str,
    now: DateTime<Utc>,
) -> Result<JobStatus, JobError> {
    fail_with_retry_at(executor, job, error, now + backoff(job.attempts + 1), now).await
}

/// Charge the same attempt as [`fail`] with an explicit retry time.
pub async fn fail_with_retry_at<'e>(
    executor: impl PgExecutor<'e>,
    job: &Job,
    error: &str,
    retry_at: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Result<JobStatus, JobError> {
    let attempts = job.attempts + 1;
    let (status, run_at) = if attempts >= job.max_attempts {
        (JobStatus::Failed, job.run_at)
    } else {
        (JobStatus::Pending, retry_at)
    };
    let status_text = if status == JobStatus::Failed {
        "failed"
    } else {
        "pending"
    };
    transition(
        executor,
        job,
        "status = $3, attempts = $4, run_at = $5, last_error = $6, updated_at = $7",
        |q| {
            q.bind(status_text)
                .bind(attempts)
                .bind(run_at)
                .bind(error.to_owned())
                .bind(now)
        },
    )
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
