-- Browsers that entered the installation's access key. Like `session`, a
-- system table: it belongs to no Account and is reached only by its digest.
CREATE TABLE access_session (
    id_hash bytea PRIMARY KEY CHECK (octet_length(id_hash) = 32),
    expires_at timestamptz NOT NULL
);
CREATE INDEX access_session_expiry_idx ON access_session (expires_at);
GRANT DELETE ON access_session TO dmchat_app;
