-- The Account's held events, newest first (issue #33). Taps with an invalid
-- payload are noise from outside and never listed.
CREATE INDEX comment_event_held_idx ON comment_event (account_id, received_at DESC, id DESC)
    WHERE hold_reason IS NOT NULL;
CREATE INDEX message_event_held_idx ON message_event (account_id, received_at DESC, id DESC)
    WHERE hold_reason IS NOT NULL AND hold_reason <> 'invalid_payload';
