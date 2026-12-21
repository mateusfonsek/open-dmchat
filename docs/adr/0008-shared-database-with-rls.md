# Shared database with row-level tenant isolation

Status: accepted (2026-12-15)

All Accounts share one Postgres schema. Every tenant-owned row carries a non-null
`account_id`, and unique keys and indexes are prefixed with it. Isolation is
enforced twice: the data-access layer requires an account context for every
query (no unscoped repository methods outside explicit system code), and
Postgres Row-Level Security policies keyed by a per-transaction
`app.account_id` setting act as defense in depth. We rejected schema- or
database-per-tenant: thousands of small tenants make migrations and connections
an operational burden for little extra isolation once RLS is in place.

## Consequences

- Integration tests must prove that Account A cannot read or affect Account B.
- Tokens are encrypted at rest with an instance key and never sent to the browser.
- The api and worker connect as a runtime role that owns nothing and has only
  row privileges, so it cannot switch RLS off; a separate migrator role owns the
  schema and runs migrations.
