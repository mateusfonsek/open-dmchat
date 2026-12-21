-- Routing safety (ADR-0003, ADR-0012): Account routing settings, why an
-- inbound event started nothing, message echoes (human reply detection) and
-- the lookups the routing rules need.

-- Account settings: how long a human reply pauses a contact, and the loop
-- guards.
ALTER TABLE account
    ADD COLUMN human_reply_pause_hours integer NOT NULL DEFAULT 24
        CHECK (human_reply_pause_hours BETWEEN 1 AND 720),
    ADD COLUMN max_steps_per_run integer NOT NULL DEFAULT 50
        CHECK (max_steps_per_run BETWEEN 1 AND 1000),
    ADD COLUMN max_runs_per_contact_per_hour integer NOT NULL DEFAULT 10
        CHECK (max_runs_per_contact_per_hour BETWEEN 1 AND 1000);

-- A comment that matched a trigger but started nothing records why.
ALTER TABLE comment_event
    ADD COLUMN hold_reason text CHECK (hold_reason IN ('paused', 'max_runs_per_hour'));

-- Inbound messaging events, deduplicated on the platform message id
-- (ADR-0009). Release 0 records echoes: messages the Instagram account sent.
-- Message text is not stored: routing needs only the id and the recipient.
CREATE TABLE message_event (
    id                  uuid PRIMARY KEY,
    account_id          uuid NOT NULL,
    channel_account_id  uuid NOT NULL,
    contact_id          uuid NOT NULL,
    kind                text NOT NULL CHECK (kind IN ('echo')),
    mid                 text NOT NULL,
    status              text NOT NULL DEFAULT 'pending'
                        CHECK (status IN ('pending', 'recorded', 'human_reply')),
    received_at         timestamptz NOT NULL,
    UNIQUE (account_id, id),
    UNIQUE (account_id, mid),
    FOREIGN KEY (account_id, contact_id) REFERENCES contact (account_id, id) ON DELETE CASCADE,
    FOREIGN KEY (account_id, channel_account_id)
        REFERENCES channel_account (account_id, id) ON DELETE CASCADE
);
ALTER TABLE message_event ENABLE ROW LEVEL SECURITY;
ALTER TABLE message_event FORCE ROW LEVEL SECURITY;
CREATE POLICY message_event_scope ON message_event
    USING (account_id = nullif(current_setting('app.account_id', true), '')::uuid);

-- Echo matching: is this platform message id one of our sends?
CREATE INDEX outbound_message_platform_idx ON outbound_message (account_id, platform_message_id)
    WHERE platform_message_id IS NOT NULL;
-- Unsettled sends of a contact (an echo may arrive before its send is recorded).
-- Partial index predicate mirrors run::OUTBOUND_TERMINAL.
CREATE INDEX outbound_message_contact_unsettled_idx ON outbound_message (account_id, contact_id)
    WHERE status NOT IN ('sent', 'failed');
-- Runs per contact per hour (loop guard).
CREATE INDEX run_contact_idx ON run (account_id, contact_id, created_at DESC);
