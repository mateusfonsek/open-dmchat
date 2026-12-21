-- Follow gate (issue #8) and tap outcomes.

-- How many times each condition with a visit limit was evaluated, by node id
-- (`{"<node id>": <count>}`). A run started by a tap copies the counts of the
-- run that sent the button, so a loop through taps is counted across runs.
ALTER TABLE run
    ADD COLUMN visits jsonb NOT NULL DEFAULT '{}'::jsonb;

-- What a tap did: the run it continued or started, or why it was held back.
ALTER TABLE message_event
    DROP CONSTRAINT message_event_status_check,
    ADD CONSTRAINT message_event_status_check CHECK (
        status IN ('pending', 'recorded', 'human_reply', 'continued_run', 'started_run')
    ),
    ADD COLUMN run_id uuid,
    ADD COLUMN hold_reason text CHECK (hold_reason IN (
        'paused', 'max_runs_per_hour', 'inactive_automation', 'invalid_payload'
    )),
    ADD CONSTRAINT message_event_run_fk FOREIGN KEY (account_id, run_id)
        REFERENCES run (account_id, id) ON DELETE SET NULL (run_id);
