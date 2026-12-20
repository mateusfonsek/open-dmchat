-- Append-only log of webhook deliveries (ADR-0009). A delivery is stored before
-- it is routed to an Account, so this is a system table without account_id.
-- Rows are purged after 30 days.

CREATE TABLE raw_event (
    id            BIGSERIAL PRIMARY KEY,
    channel       TEXT NOT NULL,
    payload       JSONB NOT NULL,
    status        TEXT NOT NULL DEFAULT 'pending'
                  CHECK (status IN ('pending', 'processed', 'dropped')),
    received_at   TIMESTAMPTZ NOT NULL,
    processed_at  TIMESTAMPTZ
);

CREATE INDEX raw_event_received_at_idx ON raw_event (received_at);
