-- Local development and CI only: these passwords are public.
-- dmchat_migrator owns the schema and runs migrations (`migrate` command,
-- MIGRATION_DATABASE_URL). CREATEDB lets sqlx create a database per test;
-- CREATEROLE lets the role tests create throwaway roles.
CREATE ROLE dmchat_migrator LOGIN NOSUPERUSER NOBYPASSRLS CREATEDB CREATEROLE PASSWORD 'dmchat';
-- dmchat_app is the runtime role of api and worker (DATABASE_URL): the
-- migrations grant it row access only, so it cannot switch RLS off.
CREATE ROLE dmchat_app LOGIN NOSUPERUSER NOBYPASSRLS NOCREATEDB PASSWORD 'dmchat';
ALTER DATABASE dmchat OWNER TO dmchat_migrator;
REVOKE CREATE ON SCHEMA public FROM PUBLIC;
