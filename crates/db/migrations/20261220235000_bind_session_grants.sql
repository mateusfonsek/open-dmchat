-- Old sessions cannot prove which Business connection originally granted
-- access. Require a fresh sign-in instead of inferring it from current data.
DELETE FROM session;
ALTER TABLE session
    DROP COLUMN id,
    ADD COLUMN id_hash bytea PRIMARY KEY CHECK (octet_length(id_hash) = 32),
    ADD COLUMN business_connection_id uuid NOT NULL REFERENCES business_connection(id);
