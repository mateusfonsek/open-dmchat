-- Local development and CI only. CREATEDB lets sqlx create a database per test.
CREATE ROLE dmchat_app LOGIN CREATEDB PASSWORD 'dmchat';
ALTER DATABASE dmchat OWNER TO dmchat_app;
