-- A Business connection and a session can span Accounts. Only system
-- operations resolve grants, reconcile sign-ins and route webhook entries.
CREATE TABLE business_connection (
    id uuid PRIMARY KEY,
    client_business_id text UNIQUE NOT NULL,
    encrypted_token bytea NOT NULL,
    status text NOT NULL CHECK (status IN ('ok','broken'))
);

ALTER TABLE channel_account
    ADD COLUMN business_connection_id uuid REFERENCES business_connection(id),
    ADD COLUMN username text,
    ADD COLUMN picture text,
    ADD COLUMN subscribed_at timestamptz,
    ADD UNIQUE (account_id);
CREATE INDEX channel_business_idx ON channel_account (business_connection_id);

CREATE TABLE session (
    id uuid PRIMARY KEY,
    account_ids uuid[] NOT NULL,
    expires_at timestamptz NOT NULL
);
CREATE INDEX session_expiry_idx ON session (expires_at);

ALTER TABLE account ENABLE ROW LEVEL SECURITY;
ALTER TABLE account FORCE ROW LEVEL SECURITY;
CREATE POLICY account_scope ON account USING (
    id = nullif(current_setting('app.account_id', true), '')::uuid
    OR current_setting('app.identity_system', true) = 'on'
);

ALTER TABLE channel_account ENABLE ROW LEVEL SECURITY;
ALTER TABLE channel_account FORCE ROW LEVEL SECURITY;
CREATE POLICY channel_scope ON channel_account USING (
    account_id = nullif(current_setting('app.account_id', true), '')::uuid
    OR current_setting('app.identity_system', true) = 'on'
);

ALTER TABLE job ENABLE ROW LEVEL SECURITY;
ALTER TABLE job FORCE ROW LEVEL SECURITY;
CREATE POLICY job_scope ON job USING (
    account_id = nullif(current_setting('app.account_id', true), '')::uuid
    OR (account_id IS NULL AND nullif(current_setting('app.account_id', true), '') IS NULL)
    OR current_setting('app.queue_claim', true) = 'on'
);
