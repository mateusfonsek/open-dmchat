# Instagram API with Unified Login (Facebook Login for Business)

Status: accepted (2026-12-15)

New Meta apps cannot use the "Instagram API with Instagram Login" setup
(`graph.instagram.com`); the dashboard only offers Unified Login. So DMChat uses
`graph.facebook.com` and signs in through Facebook Login for Business with a
login configuration. Users may still sign in with Instagram credentials, but they
need a Meta business portfolio. No Facebook Page is needed.

## Facts verified against the real API (Graph v27.0)

- The token is a business system-user token that **never expires**. It carries
  **only the permissions of the login configuration**: adding a permission to the
  app's use case does nothing until the configuration is edited and a new token is
  issued. Required: `instagram_basic`, `instagram_manage_messages`,
  `instagram_manage_comments`, `instagram_manage_engagement`.
- Adding an Instagram account in the dashboard does **not** subscribe it to
  webhooks: `POST /<IG_ID>/subscribed_apps` must run after every sign-in.
- Webhooks are delivered while the app is unpublished.
- The account's own comments and public replies also arrive as comment webhooks
  and must be ignored, or automations loop.
- The follow status of a contact fails with code 230 until the contact has
  interacted with the account; that maps to "unknown".

## Consequences

- No token refresh job. Instead, a token error marks the Business connection as
  broken and the owner is asked to sign in again.
