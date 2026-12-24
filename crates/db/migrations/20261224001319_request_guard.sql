-- A reserved call must distinguish a new pause from its own pacing slot.
-- Existing pauses still gate reservations through next_send_at.
ALTER TABLE channel_account ADD COLUMN send_paused_until timestamptz;

-- A withdrawal during HTTP must suppress retries but preserve a successful
-- delivery and its echo. No transaction stays open during the request.
ALTER TABLE outbound_message ADD COLUMN request_started boolean NOT NULL DEFAULT false;
