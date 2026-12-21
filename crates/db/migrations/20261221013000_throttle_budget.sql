-- A throttled message waits out Meta's rolling windows without charging job
-- attempts; it fails once it has been throttled for longer than the budget.
ALTER TABLE outbound_message
    ADD COLUMN throttled_since timestamptz,
    ADD COLUMN throttle_count integer NOT NULL DEFAULT 0;

-- App-wide throttling (Graph code 4) slows sends for every Instagram account.
-- One row at most; it holds no tenant data.
CREATE TABLE app_throttle (
    singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
    resume_at timestamptz NOT NULL
);
