ALTER TABLE outbound_message
    DROP CONSTRAINT outbound_message_status_check,
    ADD CHECK (status IN ('pending', 'sending', 'sent', 'failed')),
    ADD COLUMN sending_job_id bigint;
