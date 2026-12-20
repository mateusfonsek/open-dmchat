-- The single job table (ADR-0004), claimed with FOR UPDATE SKIP LOCKED.

CREATE TABLE job (
    id             BIGSERIAL PRIMARY KEY,
    kind           TEXT NOT NULL,
    -- NULL for system jobs (raw event processing, purge).
    account_id     UUID REFERENCES account (id) ON DELETE CASCADE,
    -- Jobs sharing a partition key run one at a time, in id order
    -- (e.g. one partition per contact).
    partition_key  TEXT,
    payload        JSONB NOT NULL DEFAULT '{}'::jsonb,
    status         TEXT NOT NULL DEFAULT 'pending'
                   CHECK (status IN ('pending', 'running', 'done', 'failed')),
    run_at         TIMESTAMPTZ NOT NULL,
    attempts       INTEGER NOT NULL DEFAULT 0,
    max_attempts   INTEGER NOT NULL DEFAULT 5,
    locked_until   TIMESTAMPTZ,
    -- New random value on every claim; state changes must present it, so a
    -- worker whose lease expired cannot overwrite a newer claimant's result.
    claim_id       UUID,
    last_error     TEXT,
    created_at     TIMESTAMPTZ NOT NULL,
    updated_at     TIMESTAMPTZ NOT NULL
);

-- Claiming: ready pending jobs and running jobs whose lease expired.
CREATE INDEX job_claim_idx ON job (run_at, id) WHERE status IN ('pending', 'running');
-- Per-partition ordering check.
CREATE INDEX job_partition_idx ON job (partition_key, id)
    WHERE partition_key IS NOT NULL AND status IN ('pending', 'running');
CREATE INDEX job_account_id_idx ON job (account_id) WHERE account_id IS NOT NULL;
