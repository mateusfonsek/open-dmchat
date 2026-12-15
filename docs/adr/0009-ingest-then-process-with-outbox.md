# Webhooks are only stored and queued; processing is idempotent; sends go through an outbox

Status: accepted (2026-12-15)

Meta delivers webhooks at least once, in batches, with no history to recover
from. The webhook handler therefore only verifies `X-Hub-Signature-256` on the
raw body, inserts a `raw_event`, enqueues a job and returns 200. Processing is
idempotent: events are deduplicated on platform ids (message `mid`, comment id,
postback `mid`) with unique constraints scoped by `account_id`. The engine
commits run state and outbound messages in one transaction (outbox); a send job
delivers each message with its own idempotency key.
