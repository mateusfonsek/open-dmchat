# Testing

Tests assert externally observable behaviour: HTTP responses, stored rows a
user could see, and calls made to Meta. CI never calls Meta.

## Primary seam: `dmchat-test-support`

End-to-end backend tests live in `crates/test-support/tests/` and use
[`TestApp`](../crates/test-support/src/app.rs), which wires together:

- the **real API router**, called in-process with real HTTP requests;
- a **fresh Postgres database per test**, created and migrated by
  `#[sqlx::test]` from `DATABASE_URL`, the migrator role (dropped after a
  passing test). The API, the worker and `app.pool` then connect as the
  runtime role `dmchat_app`, exactly as in production, so RLS and missing
  grants show up in tests. `app.migrator` is the schema owner, only for tests
  that inject faults by changing the schema;
- the **real worker**, run synchronously by `drain_jobs()`;
- a **fake clock** (`app.clock` / `app.advance(..)`) used by both the API and
  the worker, so retries, timers and retention are deterministic;
- a **fake Graph API** (`app.graph`) behind the `GraphApi` trait of
  `channel-instagram`: it records every request and answers with scripted
  responses or Meta errors.

```rust
use chrono::Duration;
use dmchat_channel_instagram::graph::GraphMethod;
use dmchat_test_support::{TestApp, fixtures, graph_error};
use serde_json::json;
use sqlx::PgPool;

#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
async fn example(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let account = app.seed_instagram_account("17840000000000001").await;

    // Script Meta's answers before they are needed.
    app.graph
        .respond(GraphMethod::Post, "/17840000000000001/messages", json!({"message_id": "m1"}))
        .fail(GraphMethod::Post, "/17840000000000001/messages", graph_error(10, Some(2534023)));

    // A webhook signed with the test app secret.
    let res = app
        .post_webhook(&fixtures::comment("17840000000000001", "18000000000000001", "link"))
        .await;
    assert_eq!(res.status, 200);

    // Run every job that is due now.
    app.drain_jobs().await;

    // Move time forward and run what became due (retries, delays, purge).
    app.advance(Duration::hours(1));
    app.drain_jobs().await;

    // Assert on what Meta received (illustrative: no handler sends yet).
    let sent = app.graph.calls_to(GraphMethod::Post, "/17840000000000001/messages");
    assert_eq!(sent.len(), 1);
}
```

Cheat sheet:

| Need | Use |
|---|---|
| Signed webhook | `app.post_webhook(&payload)` |
| Bad or missing signature | `app.post_webhook_raw(bytes, Some("sha256=..."))` / `None` |
| Any request | `app.get(uri)`, `app.request(Request)` → `TestResponse { status, body }` (`.text()`, `.json()`) |
| Run jobs | `app.drain_jobs()` → `Vec<Handled>` (job + outcome or error) |
| Time | `app.advance(Duration)`, `app.clock.set(..)`, `app.clock_now()` |
| Meta answers | `app.graph.respond(..)`, `app.graph.fail(.., graph_error(code, subcode))`; unscripted calls answer `{}` |
| A slow Meta call | `let hold = app.graph.hold(method, path)`; `hold.started().await` once in flight, `hold.release()` to answer |
| Meta calls made | `app.graph.calls()`, `app.graph.calls_to(method, path)` |
| Data setup | `app.seed_instagram_account(ig_id)`, `app.disconnect_account(id)` |
| Access key | `app.with_access_key(key)`; without it the API asks for none |
| Signed-in owner | `app.sign_in_account(business, ig_id)` → `(cookie, account_id)`; `app.send_json(method, uri, &cookie, &body)` |
| Payloads | `fixtures::comment(..)`, `fixtures::delivery(..)`, `fixtures::Comment::new(id, text).on(media).by(author).reply_to(parent).delivery(ig)` (synthetic ids only) |
| Echoes (our sends, human replies) | `fixtures::echo(ig, to, mid, text)`, `fixtures::echo_entry(..)` for batches |

`TestApp::new` seeds the shipped templates like the api does at startup.
`crates/test-support/tests/quick_automation.rs` shows the whole Quick
Automation journey (create, save, Activate, comment, private reply).

Grow the harness instead of reaching around it: add fixtures to
`fixtures.rs` and setup helpers to `TestApp` as new tickets need them.
Fixtures are synthetic; never paste captured payloads, real ids or usernames.

Every endpoint that touches tenant data needs an isolation test: seed two
Accounts and prove Account A cannot read or affect Account B.

## Secondary seam: pure functions

Combinatorial cases of the pure crates (`route`, `step`, `render`, keyword
matching) are unit-tested inside those crates, without a database.

## Running

```sh
docker compose up -d
export DATABASE_URL=postgres://dmchat_migrator:dmchat@localhost:5432/dmchat
cargo test --workspace
```

`DATABASE_URL` must be the migrator role of
[`scripts/dev-role.sql`](../scripts/dev-role.sql); the harness connects as
`dmchat_app` with that script's password. Tests outside `TestApp` that use the
`#[sqlx::test]` pool directly switch with `dmchat_db::testing::runtime_pool`.
`crates/test-support/tests/database_roles.rs` proves the runtime role owns
nothing and cannot switch row-level security off.

The `jobs` crate has its own queue tests in `crates/jobs/tests/` (claiming,
`SKIP LOCKED`, leases and claim tokens, retries, periodic budget reset,
partition order under concurrent enqueues, advisory locks).

## Sign-in and Account scope

`app.sign_in("portfolio", &["101", "102"]).await` scripts Graph, visits
the start and callback routes, and returns a cookie for
`app.with_cookie("GET", "/api/accounts", &cookie).await`. Use
`app.start_sign_in()` for custom callback and failure scenarios.

For Account data, check session membership before calling
`dmchat_db::account::begin(pool, id)`. This sets `app.account_id` for one
transaction. Use an explicit Account predicate as well. The queue claims
across Accounts in its own transaction. System handlers can call
`dmchat_jobs::enqueue_for_account(conn, account_id, job, now)` inside their
transaction to schedule Account work and retain the parent claim. Webhook routing and sign-in
reconciliation have separate system scopes. Raw deliveries, sessions and
Business connections are system data.

Run `npm ci`, `npm run lint`, `npm run typecheck`, `npm test` and
`npm run build` in `web/`. Cargo tests regenerate the Account type in
`web/src/generated/`.
