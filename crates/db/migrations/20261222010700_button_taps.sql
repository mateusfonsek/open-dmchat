ALTER TABLE message_event
    DROP CONSTRAINT message_event_kind_check,
    ADD COLUMN tap_payload text,
    ADD CONSTRAINT message_event_kind_check CHECK (
        (kind = 'echo' AND tap_payload IS NULL) OR
        (kind = 'tap' AND tap_payload IS NOT NULL)
    );
