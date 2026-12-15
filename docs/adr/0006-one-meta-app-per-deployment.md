# One Meta app per deployment

Status: accepted (2026-12-15)

Every Account signs in through the same OAuth client, so each deployment of
DMChat is configured with exactly one Meta app (`META_APP_ID`,
`META_APP_SECRET`, `META_LOGIN_CONFIG_ID`, `WEBHOOK_VERIFY_TOKEN`). We rejected
"every operator brings their own Meta app" because it is incompatible with
multi-tenant sign-in.

## Consequences

- **Private mode** (default for self-hosters): the app stays in development or
  Live with Standard Access; Instagram accounts are added as testers. No App Review.
- **Public mode**: the deployment owner becomes a Tech Provider (verified business
  portfolio) and passes App Review for Advanced Access. This needs a privacy
  policy, data-deletion and deauthorize callbacks, which are out of the first release.
- One webhook endpoint per deployment; events are routed to Accounts by the
  Instagram account id in `entry[].id`.
