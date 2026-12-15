# One Postgres job table; per-contact advisory locks; timers cancelled by guard

Status: accepted (2026-12-15)

All background work (inbound processing, engine steps, outbound sends, delays,
question expiry) is a row in a single `job` table (`kind`, `run_at`,
`account_id`, `partition_key`, `attempts`, `locked_until`), claimed with
`FOR UPDATE SKIP LOCKED`. There is no Redis or external queue.

- **Per-contact serialization**: inbound and engine jobs are short, database-only
  transactions that take `pg_try_advisory_xact_lock` on the contact. If the lock
  is taken, the job goes back to the queue. Jobs for the same contact are handled
  in arrival order (job id); events are never reordered by Meta's timestamps.
- **Send jobs** call Meta over HTTP, so they do **not** hold the contact lock.
  They are throttled per Instagram account instead.
- **Timers are cancelled by a guard, not by deletion**: a timer job carries
  `run_id` and the run's `wait_seq` at scheduling time. Every time a run advances
  or is cancelled it increments `wait_seq`, so a stale timer fires and does
  nothing. No code path has to find and delete pending jobs.
