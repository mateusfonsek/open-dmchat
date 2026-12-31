# open-dmchat

Open-source, multi-tenant Instagram DM automation.

## Before you write anything

Read `GLOSSARY.md`. Comments that cite `ADR-<n>` name settled design decisions:
follow them. Their full text is kept outside the repository; if you have it in
`docs/adr/`, read the ones that touch your area. If your work seems to need a different decision,
stop and say so in your report instead of silently diverging. The Release 0 spec
is GitHub issue #1; each ticket is a sub-issue of it.

## Hard rules

- Everything written in the repo (code, comments, docs, commits, issues, PRs) is
  in **English**. The only translations are `README.pt-BR.md` and
  `docs/install.pt-BR.md`: write the English original first, then update them to
  match. Use the glossary's terms; never its `_Avoid_` synonyms.
- **Never name competitor products** anywhere in the repo, issues or PRs.
  Describe behaviour on its own merits. The only exceptions are the GitHub
  description and topics, and one line of each README, because people search for
  an alternative by name.
- **Never name or target a hosting provider.** DMChat ships a container image
  (`api` + `worker` entrypoints), needs Postgres and serves a static front end.
  No provider-specific config files. Use `example.com` in examples.
- **Never commit secrets, real ids, usernames or captured payloads.** Test
  fixtures are synthetic. Refer to secrets by env var name only.
- Meta behaviour verified against the real API beats Meta's
  documentation. Instagram Login (`graph.instagram.com`) is unavailable: always
  use Unified Login on `graph.facebook.com`.
- Message buttons are button templates (postback / URL, max 3, text max 640);
  quick replies only when explicitly asked for.

## Architecture in one breath

Cargo workspace: pure crates (`core`, `flow-engine`, `content`) with no I/O and
no dependency on channel crates; `channel-sdk` (adapter trait, normalised
events); `channel-instagram`; `db` (sqlx, migrations, RLS); `jobs` (Postgres job
table, `SKIP LOCKED`, per-contact advisory locks, outbox); binaries `api` (axum)
and `worker`. Front end in `web/` (React + TypeScript + Vite, i18n: English
default, Brazilian Portuguese). Templates in `templates/<id>/v<N>.json`.

## Testing

- Primary seam: real HTTP into the API router + real Postgres (Docker) + the
  worker draining jobs synchronously with a fake clock + a **fake Graph client**
  behind the adapter trait that records calls and returns scripted responses.
- Secondary seam: the pure functions (`route`, `step`, `render`, keyword matching).
- Test external behaviour, not internals. CI never calls Meta.
- Every endpoint that touches tenant data needs an isolation test (Account A
  cannot read or affect Account B).
- The runtime database role owns nothing and has reviewed privileges per table.
  A migration that adds a table must add it to the runtime privileges test and
  grant `DELETE` explicitly only if the runtime really deletes from it. Tests
  connect with the migrator URL; never run DDL through the runtime pool.

## Workflow

- One branch per ticket, named `issue-<n>-<slug>`. Small commits; message
  subject in the imperative.
- Before opening a PR: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`,
  `cargo test` (and the front-end lint/test when `web/` changed) all pass.
- Workflow actions are pinned to a commit, with the version in a comment. A new
  advisory fails the Dependencies workflow: update the package, or explain the
  exception in `deny.toml`.
- Open the PR against `main` with `Closes #<n>`.

## Agent skills

### Issue tracker

Issues and specs live in GitHub Issues of MateusFonseK/open-dmchat (via the `gh` CLI).

### Triage labels

Default vocabulary: needs-triage, needs-info, ready-for-agent, ready-for-human, wontfix.

### Domain docs

Single-context: one `GLOSSARY.md` at the repo root.
