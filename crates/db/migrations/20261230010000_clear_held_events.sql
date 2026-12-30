-- Held events leave the owner's list when they are cleared or expire. The row
-- stays, without the comment's text: its platform id is what keeps a repeated
-- delivery from being handled again (ADR-0009).
ALTER TABLE comment_event ADD COLUMN cleared_at timestamptz;
ALTER TABLE message_event ADD COLUMN cleared_at timestamptz;

DROP INDEX comment_event_held_idx;
DROP INDEX message_event_held_idx;
CREATE INDEX comment_event_held_idx ON comment_event (account_id, received_at DESC, id DESC)
    WHERE hold_reason IS NOT NULL AND cleared_at IS NULL;
CREATE INDEX message_event_held_idx ON message_event (account_id, received_at DESC, id DESC)
    WHERE hold_reason IS NOT NULL AND hold_reason <> 'invalid_payload' AND cleared_at IS NULL;

-- Retention clears old events of every Account at once, like the ledger of
-- sent messages, under the same transaction-local flag. It reads contacts to
-- spare the paused ones, and can neither insert nor delete.
CREATE POLICY comment_event_retention_read ON comment_event FOR SELECT
    USING (current_setting('app.retention_purge', true) = 'on');
CREATE POLICY comment_event_retention_clear ON comment_event FOR UPDATE
    USING (current_setting('app.retention_purge', true) = 'on');
CREATE POLICY message_event_retention_read ON message_event FOR SELECT
    USING (current_setting('app.retention_purge', true) = 'on');
CREATE POLICY message_event_retention_clear ON message_event FOR UPDATE
    USING (current_setting('app.retention_purge', true) = 'on');
CREATE POLICY contact_retention_read ON contact FOR SELECT
    USING (current_setting('app.retention_purge', true) = 'on');
