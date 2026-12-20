# DMChat

Open-source, multi-tenant Instagram DM automation: comments, messages and
button taps start automations that reply on the owner's behalf. Self-hostable
anywhere that runs a container, Postgres and static files. Licensed under the
AGPL-3.0.

Domain vocabulary lives in [`GLOSSARY.md`](GLOSSARY.md); settled decisions in
[`docs/adr/`](docs/adr/).

## Development

Requirements: stable Rust and Docker.

```sh
cp .env.example .env          # then fill in the Meta values
docker compose up -d          # Postgres on localhost:5432
cargo run --bin api           # HTTP API on :8080 (runs migrations on start)
cargo run --bin worker        # background jobs
```

Meta needs a public HTTPS URL to deliver webhooks: expose the local API with
any HTTPS tunnel and register `https://<your-tunnel>/webhooks/instagram` as the
callback URL, with `WEBHOOK_VERIFY_TOKEN` as the verify token.

### Tests

The tests need a Postgres reachable through `DATABASE_URL`; each test gets its
own throwaway database.

```sh
docker compose up -d
export DATABASE_URL=postgres://dmchat:dmchat@localhost:5432/dmchat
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
