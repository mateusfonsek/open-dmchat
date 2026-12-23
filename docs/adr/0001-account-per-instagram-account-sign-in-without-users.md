# One Account per Instagram account; sign-in grants Accounts, there is no User

Status: accepted (2026-12-15)

Each Instagram account is its own Account (tenant). Sign-in goes through Meta's
business login, which returns a token owned by a system user of the client's
business portfolio, not by the person signing in. The only thing a sign-in proves
is "whoever just finished this flow has access to business X and Instagram
accounts [a, b, c]". So DMChat has **no User entity**: a session grants access to
the set of Accounts covered by the sign-in that created it, and an account
switcher between them is part of the MVP. Team members with their own identities
are deferred.

## Consequences

- A sign-in that shares several Instagram accounts creates (or opens) one Account
  per Instagram account. The Instagram account id is the identity key; the
  username is display only.
- **The most recent sign-in wins**: an Instagram account's channel connection
  points to the Business connection of the latest sign-in that included it, even
  if that is a different business portfolio.
- When the same business signs in again **without** an Instagram account it had
  shared before, that Account becomes **disconnected**: its automations stop and
  its data is kept.
- Issuing a new token does **not** invalidate the previous one of the same
  business (measured with dashboard tokens, see
  `docs/research/meta-api-behaviour.md`). DMChat keeps only the latest; revoking
  an old token is a manual step in the business portfolio.
