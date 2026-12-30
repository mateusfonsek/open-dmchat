# DMChat

Open-source, multi-tenant Instagram DM automation: comments, messages and
button taps start automations that reply on the owner's behalf. Self-hostable
anywhere that runs a container, Postgres and static files. Licensed under the
[AGPL-3.0](LICENSE).

Domain vocabulary lives in [`GLOSSARY.md`](GLOSSARY.md); settled decisions in
[`docs/adr/`](docs/adr/).

## What it does

Version 0.2.0 covers one automation, end to end: someone comments a keyword on
your post and gets your link by direct message.

- Sign in with a professional Instagram account; one sign-in can cover several.
- React to a post or to any post, with keywords and exclude keywords.
- Like the comment and reply publicly (optional).
- Welcome message with a button, and a request to follow first (optional).
- Link message with one to three buttons.
- Pause for a contact when you answer by hand, and resume them when you want.
- Live preview of the whole conversation while you write it.
- Activity: what every run did, and why something was not sent.
- A complete interface on phones and computers.
- English and Brazilian Portuguese.

It runs in **private mode**: only Instagram accounts added as testers of your
own Meta app can sign in. See the [changelog](CHANGELOG.md) for known limits.

## Quick start

With Docker Compose, a public hostname and ports 80 and 443 available, run
the following from the checkout. Use the [Meta app guide](docs/meta-app-setup.md)
to obtain the app settings and the [self-hosting guide](docs/self-hosting.md)
for key generation and the environment reference.

```sh
umask 077
cp -n .env.self-host.example .env.self-host  # first install only, fill in all values
docker compose --env-file .env.self-host -f compose.self-host.yml up -d --build --wait
```

Open your HTTPS origin and finish webhook verification before signing in.
The default `docker-compose.yml` runs only the development database.

## Development

Requirements: stable Rust, Docker and Node.js 24.

```sh
cp .env.example .env          # fill in Meta values and TOKEN_ENCRYPTION_KEY
docker compose up -d          # Postgres on localhost:5432
cargo run --bin migrate       # apply migrations as the migrator role
cargo run --bin api           # HTTP API on :8080
cargo run --bin worker        # background jobs
cd web && npm ci && npm run dev # UI and /api proxy on :5173
```

For public HTTPS callbacks and secure cookies, follow the
[local tunnel guide](docs/self-hosting.md#local-development-with-any-https-tunnel).
Use `openssl rand -hex 32` to generate `TOKEN_ENCRYPTION_KEY` once.

Migrations run as `dmchat_migrator`, which owns the schema
(`MIGRATION_DATABASE_URL`). API and worker connect as `dmchat_app`
(`DATABASE_URL`), which can only read and write rows, and refuse to start
before `migrate` has applied every migration. Compose creates both roles on a
fresh volume. An older volume has the tables owned by `dmchat_app` (created
after sign-in) or by `dmchat` (created before it, without `dmchat_app`). For
either, run the following once, then set `DATABASE_URL` and
`MIGRATION_DATABASE_URL` in `.env` as in `.env.example` and run
`cargo run --bin migrate`:

```sh
docker compose exec -T postgres psql -U dmchat -d dmchat -v ON_ERROR_STOP=1 <<'SQL'
DO $$ BEGIN
  IF NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'dmchat_migrator') THEN
    CREATE ROLE dmchat_migrator LOGIN CREATEDB CREATEROLE PASSWORD 'dmchat';
  END IF;
  IF NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'dmchat_app') THEN
    CREATE ROLE dmchat_app LOGIN PASSWORD 'dmchat';
  END IF;
END $$;
ALTER ROLE dmchat_app NOCREATEDB;
ALTER DATABASE dmchat OWNER TO dmchat_migrator;
REVOKE CREATE ON SCHEMA public FROM PUBLIC;
-- Tables (with their indexes and sequences) and functions of the application.
DO $$ DECLARE object text; BEGIN
  FOR object IN SELECT 'TABLE ' || oid::regclass FROM pg_class
                WHERE relnamespace = 'public'::regnamespace AND relkind IN ('r', 'p')
                UNION ALL
                SELECT 'FUNCTION ' || oid::regprocedure FROM pg_proc
                WHERE pronamespace = 'public'::regnamespace LOOP
    EXECUTE format('ALTER %s OWNER TO dmchat_migrator', object);
  END LOOP;
END $$;
SQL
```

### Tests

The tests need a Postgres reachable through `DATABASE_URL` as the migrator
role: each test gets its own throwaway database, migrated by the migrator, and
runs the API and worker as the runtime role.

```sh
docker compose up -d
export DATABASE_URL=postgres://dmchat_migrator:dmchat@localhost:5432/dmchat
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

See [`docs/testing.md`](docs/testing.md) for the test harness.

### Layout

| Path | What |
|---|---|
| `crates/core`, `crates/flow-engine`, `crates/content` | Pure domain crates (no I/O) |
| `crates/channel-sdk` | Channel adapter contracts and normalised events |
| `crates/channel-instagram` | Webhook signature and parsing, Graph API client |
| `crates/db` | Migrations (`crates/db/migrations`) and repositories |
| `crates/jobs` | Postgres job queue, retries, per-contact locks |
| `crates/api` | `api` binary (axum) |
| `crates/worker` | `worker` binary (job consumers) |
| `crates/test-support` | Test harness and end-to-end backend tests |

New migrations use a timestamp prefix (`sqlx migrate add <name>` from
`crates/db`, or a `YYYYMMDDHHMMSS_<name>.sql` file); never edit a migration
that is already on `main`.
