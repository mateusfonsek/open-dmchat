# DMChat

Open-source, multi-tenant Instagram DM automation: comments, messages and
button taps start automations that reply on the owner's behalf. Self-hostable
anywhere that runs a container, Postgres and static files. Licensed under the
[AGPL-3.0](LICENSE).

Domain vocabulary lives in [`GLOSSARY.md`](GLOSSARY.md); settled decisions in
[`docs/adr/`](docs/adr/).

## Release 0 and quick start

Release 0 targets private deployments with tester accounts. Its scope includes
sign-in and Account switching, a comment-to-DM Quick Automation with keyword
matching, optional public replies and a follow gate, link buttons and Activity.
Features are landing incrementally.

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
cargo run --bin api           # HTTP API on :8080 (runs migrations on start)
cargo run --bin worker        # background jobs
cd web && npm ci && npm run dev # UI and /api proxy on :5173
```

For public HTTPS callbacks and secure cookies, follow the
[local tunnel guide](docs/self-hosting.md#local-development-with-any-https-tunnel).
Use `openssl rand -hex 32` to generate `TOKEN_ENCRYPTION_KEY` once.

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
