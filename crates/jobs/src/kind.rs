//! Job kinds. The worker dispatches on these strings.

/// Process one stored webhook delivery. Payload: `{"raw_event_id": <i64>}`.
pub const PROCESS_RAW_EVENT: &str = "process_raw_event";

/// Periodic retention: delete raw events older than 30 days and finished jobs.
/// A single system job that reschedules itself.
pub const PURGE: &str = "purge";

/// Route one recorded comment and start its run. Account job, partitioned by
/// contact. Payload: `{"comment_event_id": "<uuid>"}`.
pub const PROCESS_COMMENT: &str = "process_comment";

/// Deliver one outbound message (outbox). Account job, not partitioned: it
/// calls Meta and must not hold the contact lock (ADR-0004).
/// Payload: `{"outbound_message_id": "<uuid>"}`.
pub const SEND_OUTBOUND: &str = "send_outbound";
