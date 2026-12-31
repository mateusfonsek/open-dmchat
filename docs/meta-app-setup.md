# The Meta app

To create one, follow [step 4 of the installation guide](install.md#4-create-the-meta-app).
This page explains what the app allows and what to do when you change it.

One Meta app serves the whole deployment. DMChat uses the **Instagram API with
Unified Login** (Facebook Login for Business) on `graph.facebook.com`. New apps
cannot use the Instagram Login setup, and a Facebook Page is unnecessary.

## Who can use it

| | Private mode | Public mode |
|---|---|---|
| Who can connect an Instagram account | accounts invited as Instagram Testers | anyone |
| Access level | Standard Access | Advanced Access |
| App state | unpublished | Live |
| Needs | nothing else | verified business portfolio, Tech Provider status and App Review |

DMChat supports **private mode**. Public mode also requires data-deletion and
deauthorize callbacks, which DMChat does not implement yet.

These limits are about who **connects** an account. People who comment are not
connecting anything: in our test of December 2026, with an unpublished app and
Standard Access, someone with no role in the app commented and got the reply, the
direct message and the link. Meta's documentation asks for a Live app and Advanced
Access for comment webhooks, so this may change.

## When you change something

- **Permissions.** Each token carries the permissions the login configuration had
  at sign-in. Update the app's use case **and** the configuration, then sign in
  again for each affected Business connection.
- **Your address.** Update `PUBLIC_URL`, the redirect URL and the webhook's callback
  URL together.
- **Verify token.** Change `WEBHOOK_VERIFY_TOKEN` and the value in the Meta app
  together.
- **Instagram accounts.** Every sign-in has to include all the accounts of that
  portfolio. The ones left out are disconnected.

The Meta app chooses the webhook fields. DMChat separately subscribes each shared
Instagram account, with `POST /<IG_ID>/subscribed_apps`, at every sign-in.
Deliveries are checked against `META_APP_SECRET`, so anything between Meta and
DMChat must keep the request body intact.

To see whether events arrive, without printing personal data, compare this before
and after a comment:

```sh
docker compose exec postgres psql -U dmchat_app -d dmchat -c 'SELECT count(*) FROM raw_event'
```
