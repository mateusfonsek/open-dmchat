-- Two database roles (ADR-0008): the role running migrations owns every
-- object, and the runtime role `dmchat_app` (api and worker) only reads and
-- writes rows. Without ownership the runtime role cannot alter tables, switch
-- row-level security off or create objects. It never gets TRUNCATE or
-- TRIGGER, which row-level security does not cover.
DO $$
BEGIN
    IF current_user = 'dmchat_app' THEN
        RAISE EXCEPTION 'run migrations as the migrator role, not as the runtime role dmchat_app';
    END IF;
END $$;

GRANT SELECT, INSERT, UPDATE ON ALL TABLES IN SCHEMA public TO dmchat_app;
GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA public TO dmchat_app;
-- DELETE only where the runtime deletes rows. Cascades from these deletes run
-- with the owner's privileges. Accounts and their Instagram accounts are
-- never deleted (disconnection is an update).
GRANT DELETE ON automation, job, outbound_message, raw_event, run, sent_message,
    session, trigger TO dmchat_app;
-- The migration history is read-only: api and worker check that the schema is
-- current at startup.
REVOKE INSERT, UPDATE ON _sqlx_migrations FROM dmchat_app;

-- Tables and sequences created by later migrations get the same baseline; a
-- migration that needs DELETE grants it explicitly.
ALTER DEFAULT PRIVILEGES IN SCHEMA public
    GRANT SELECT, INSERT, UPDATE ON TABLES TO dmchat_app;
ALTER DEFAULT PRIVILEGES IN SCHEMA public
    GRANT USAGE, SELECT ON SEQUENCES TO dmchat_app;
