# Stack: native Rust backend, Postgres for data and jobs, React front; hosting-agnostic

Status: accepted (2026-12-15)

| Concern | Choice |
|---|---|
| Backend | Rust (stable), Cargo workspace; axum on tokio; sqlx |
| Database | PostgreSQL, also used for jobs and timers (ADR-0004) |
| Frontend | TypeScript + React (Vite) + React Flow; types generated from Rust |
| Deliverables | One container image with two entrypoints (`api`, `worker`) and a static front-end build |
| Self-hosting | `docker compose` (api, worker, postgres) + the static front |
| Local dev | Postgres in Docker; Meta reaches the local API through any HTTPS tunnel |

DMChat prescribes **no hosting provider**. Anything that runs a container, a
Postgres database and static files can host it, and the repo must not depend on
or document a specific provider as the way to deploy.

The domain core (flow engine, routing policy, content validation) is a pure
crate with no I/O, and channel crates depend on the core, never the reverse.

## Considered options

- **Rust compiled to wasm on an edge-functions platform**, with that platform's
  queues and durable objects: rejected. No tokio or sqlx in wasm, and queues,
  timers and per-contact serialization would be locked into one vendor, which
  breaks self-hosting with `docker compose`.
- **A backend-as-a-service**: rejected; auth is Meta sign-in and plain Postgres is enough.
- **Redis / a separate job queue**: rejected; Postgres stays the only stateful service.
