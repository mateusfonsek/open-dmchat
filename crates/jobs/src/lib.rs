//! The Postgres job queue (ADR-0004).
//!
//! All background work is a row in the `job` table. A worker [`claim`]s the
//! oldest ready job with `FOR UPDATE SKIP LOCKED` and a lease
//! (`locked_until`), runs it, then reports the outcome with [`complete`],
//! [`run_again_at`], [`reschedule`] or [`fail`]. A job whose lease expires
//! (crashed or stalled worker) is claimable again; each claim carries a
//! `claim_id`, so the stale worker's later state change is refused
//! ([`JobError::LostClaim`]).
//!
//! Every function takes the current time explicitly, so tests drive the queue
//! with a fake [`Clock`].

mod clock;
pub mod kind;
mod lock;
mod queue;

pub use clock::{Clock, SystemClock};
pub use lock::{contact_partition_key, lock_partition, try_lock_partition};
pub use queue::{
    Job, JobError, JobStatus, MAX_ATTEMPTS, NewJob, backoff, claim, complete, enqueue,
    enqueue_for_account, ensure_scheduled, fail, fail_with_retry_at, find, lock_claim, reschedule,
    run_again_at,
};
