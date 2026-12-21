-- Shared across worker processes and restarts.
ALTER TABLE channel_account
    ADD COLUMN next_send_at timestamptz,
    ADD COLUMN slow_until timestamptz;
