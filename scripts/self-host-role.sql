-- Runs once on an empty Postgres volume. Only development tests need CREATEDB.
\getenv password APP_DB_PASSWORD
CREATE ROLE dmchat_app LOGIN NOSUPERUSER NOBYPASSRLS NOCREATEDB PASSWORD :'password';
ALTER DATABASE dmchat OWNER TO dmchat_app;
