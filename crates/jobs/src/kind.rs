//! Job kinds. The worker dispatches on these strings.

/// Process one stored webhook delivery. Payload: `{"raw_event_id": <i64>}`.
pub const PROCESS_RAW_EVENT: &str = "process_raw_event";

/// Periodic retention: delete raw events older than 30 days and finished jobs.
/// A single system job that reschedules itself.
pub const PURGE: &str = "purge";
