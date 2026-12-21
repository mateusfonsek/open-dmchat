-- Runs once on an empty Postgres volume.
-- dmchat_migrator owns the schema and runs migrations (`migrate` command).
-- dmchat_app is the runtime role of api and worker: the migrations grant it
-- row access only, so it cannot alter tables or switch RLS off.
\getenv migrator_password MIGRATOR_DB_PASSWORD
\getenv app_password APP_DB_PASSWORD
CREATE ROLE dmchat_migrator LOGIN NOSUPERUSER NOBYPASSRLS NOCREATEDB PASSWORD :'migrator_password';
CREATE ROLE dmchat_app LOGIN NOSUPERUSER NOBYPASSRLS NOCREATEDB PASSWORD :'app_password';
ALTER DATABASE dmchat OWNER TO dmchat_migrator;
REVOKE CREATE ON SCHEMA public FROM PUBLIC;
