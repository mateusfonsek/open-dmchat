//! Job kinds. The worker dispatches on these strings.

/// Dispatch one destination of a stored delivery. Payload contains raw_event_id
/// and destination (Instagram account id). Partitioned by destination so later
/// deliveries cannot enqueue a contact's jobs ahead of earlier ones (ADR-0004).
pub const PROCESS_RAW_EVENT: &str = "process_raw_event";

/// Periodic retention: delete raw events older than 30 days and finished jobs.
/// A single system job that reschedules itself.
pub const PURGE: &str = "purge";

/// Route one recorded comment and start its run. Account job, partitioned by
/// contact. Payload: `{"comment_event_id": "<uuid>"}`.
pub const PROCESS_COMMENT: &str = "process_comment";

/// Ordered per Instagram account and contact on a separate send partition
/// (`send:{channel account}:{contact}`). Calls to Meta never hold the
/// inbound contact lock (ADR-0004).
/// Payload: `{"outbound_message_id": "<uuid>"}`.
pub const SEND_OUTBOUND: &str = "send_outbound";

/// Route one recorded messaging event (Release 0: an echo, which may be a
/// human reply). Account job, partitioned by contact like
/// [`PROCESS_COMMENT`], so a contact's comments and messages are handled one
/// at a time in arrival order. Payload: `{"message_event_id": "<uuid>"}`.
pub const PROCESS_MESSAGE: &str = "process_message";
