//! The Postgres job queue (ADR-0004).
//!
//! All background work is a row in the `job` table. A worker [`claim`]s the
//! oldest ready job with `FOR UPDATE SKIP LOCKED` and a lease
//! (`locked_until`), runs it, then reports the outcome with [`complete`],
//! [`reschedule`] or [`fail`]. A job whose lease expires (crashed worker) is
//! claimable again.
//!
//! Every function takes the current time explicitly, so tests drive the queue
//! with a fake [`Clock`].

mod clock;
pub mod kind;
mod lock;
mod queue;

pub use clock::{Clock, SystemClock};
pub use lock::{contact_partition_key, try_lock_partition};
pub use queue::{
    Job, JobStatus, MAX_ATTEMPTS, NewJob, backoff, claim, complete, enqueue, ensure_scheduled,
    fail, find, reschedule,
};
