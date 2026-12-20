# DMChat

Open-source, multi-tenant Instagram DM automation: comments, messages and
button taps start automations that reply on the owner's behalf. Self-hostable
anywhere that runs a container, Postgres and static files. Licensed under the
AGPL-3.0.

Domain vocabulary lives in [`GLOSSARY.md`](GLOSSARY.md); settled decisions in
[`docs/adr/`](docs/adr/).

## Development

Requirements: stable Rust, Docker and Node.js 24.

```sh
cp .env.example .env          # fill in Meta values and TOKEN_ENCRYPTION_KEY
docker compose up -d          # Postgres on localhost:5432
cargo run --bin api           # HTTP API on :8080 (runs migrations on start)
cargo run --bin worker        # background jobs
cd web && npm ci && npm run dev # UI and /api proxy on :5173
```

Meta needs a public HTTPS URL to deliver webhooks: expose the local API with
any HTTPS tunnel and register `https://<your-tunnel>/webhooks/instagram` as the
callback URL, with `WEBHOOK_VERIFY_TOKEN` as the verify token.

### Sign-in setup

Generate a private 32-byte instance key with `openssl rand -hex 32` for
`TOKEN_ENCRYPTION_KEY`. Preserve it across restarts. Set `META_APP_ID` and
`META_LOGIN_CONFIG_ID` for Facebook Login for Business with a non-expiring
system-user grant and the permissions in [ADR-0007](docs/adr/0007-instagram-api-with-unified-login.md).

Serve `web/dist` (built with `npm run build` in `web/`) and reverse proxy
both `/api/*` and `/webhooks/instagram` to the `api` container on the same
origin. Forward both GET verification requests and POST deliveries to the
webhook route. Set `PUBLIC_URL` to that origin, for example
`https://app.example.com`, and register its exact `/api/auth/callback` URL
with Meta. Keep `COOKIE_SECURE=true` (default). Only local HTTP development
accepts `false`. The Vite proxy uses `http://localhost:5173/api/auth/callback`.
Sessions last 30 days. OAuth state expires in 10 minutes.

Run API and worker as a database owner without superuser or BYPASSRLS.
Compose creates this role on a fresh volume. For a volume from before sign-in,
run the following once before switching DATABASE_URL to the example value.
This transfers the existing development tables and sequences to the new role.

```sh
docker compose exec -T postgres psql -U dmchat -d dmchat < scripts/dev-role.sql
for table in _sqlx_migrations account channel_account raw_event job; do
  docker compose exec postgres psql -U dmchat -d dmchat -c "ALTER TABLE IF EXISTS $table OWNER TO dmchat_app"
done
```

### Tests

The tests need a Postgres reachable through `DATABASE_URL`; each test gets its
own throwaway database.

```sh
docker compose up -d
export DATABASE_URL=postgres://dmchat_app:dmchat@localhost:5432/dmchat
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
