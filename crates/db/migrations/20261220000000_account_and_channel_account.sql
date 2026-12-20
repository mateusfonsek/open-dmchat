-- Minimal Account and channel account, enough to route webhook entries to an
-- Account. The sign-in ticket extends both (Business connection, username,
-- picture, subscription) and adds row-level security (ADR-0008).

CREATE TABLE account (
    id          UUID PRIMARY KEY,
    status      TEXT NOT NULL DEFAULT 'active'
                CHECK (status IN ('active', 'disconnected')),
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE channel_account (
    id           UUID PRIMARY KEY,
    account_id   UUID NOT NULL REFERENCES account (id) ON DELETE CASCADE,
    channel      TEXT NOT NULL CHECK (channel IN ('instagram')),
    -- Platform id of the channel account (Instagram account id = entry[].id).
    external_id  TEXT NOT NULL,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (channel, external_id)
);

CREATE INDEX channel_account_account_id_idx ON channel_account (account_id);
