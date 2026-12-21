//! Job kinds. The worker dispatches on these strings.

/// Process one stored webhook delivery. Payload: `{"raw_event_id": <i64>}`.
///
/// Enqueued on [`INBOUND_PARTITION`]: deliveries are dispatched one at a
/// time in arrival order, so the per-contact jobs they fan out to are queued
/// in arrival order too (ADR-0004). Dispatch is short and database-only; the
/// per-contact work it queues runs in parallel across contacts.
pub const PROCESS_RAW_EVENT: &str = "process_raw_event";

/// Partition of [`PROCESS_RAW_EVENT`] jobs.
pub const INBOUND_PARTITION: &str = "inbound";

/// Periodic retention: delete raw events older than 30 days and finished jobs.
/// A single system job that reschedules itself.
pub const PURGE: &str = "purge";

/// Route one recorded comment and start its run. Account job, partitioned by
/// contact. Payload: `{"comment_event_id": "<uuid>"}`.
pub const PROCESS_COMMENT: &str = "process_comment";

/// Deliver one outbound message (outbox). Partition by run (`send:{run_id}`)
/// to preserve effect order. Calls to Meta never hold the contact lock (ADR-0004).
/// Payload: `{"outbound_message_id": "<uuid>"}`.
pub const SEND_OUTBOUND: &str = "send_outbound";

/// Route one recorded messaging event (Release 0: an echo, which may be a
/// human reply). Account job, partitioned by contact like
/// [`PROCESS_COMMENT`], so a contact's comments and messages are handled one
/// at a time in arrival order. Payload: `{"message_event_id": "<uuid>"}`.
pub const PROCESS_MESSAGE: &str = "process_message";
