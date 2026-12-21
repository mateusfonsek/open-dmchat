# Set up the Meta app

Use one Meta app for the whole deployment. These steps assume
`PUBLIC_URL=https://app.example.com`. Replace that origin everywhere with
your public HTTPS origin, including when using a tunnel.

## 1. Create the app and invite testers

1. In the Meta developer dashboard, create an app and select the Instagram
   use case for managing messages and content. Choose **Instagram API with
   Unified Login** (Facebook Login for Business). New apps cannot use the
   Instagram Login setup. DMChat uses `graph.facebook.com`.
2. In the app's basic settings, copy the app ID and secret into `META_APP_ID`
   and `META_APP_SECRET` on the server.
3. Under App roles, invite each professional Instagram account (business or
   creator) as an **Instagram Tester**. Switch to that Instagram account in
   the Instagram app or website. In settings, open **Apps and websites**
   (under Website permissions), find **Tester invites** and accept.
4. Make sure the person signing in can share the Instagram account through
   a Meta business portfolio. They can use Instagram credentials and create
   a portfolio during sign-in. A Facebook Page is unnecessary.

Release 0 uses **private mode**. Keep the app unpublished with Standard
Access and use testers. Webhooks work while unpublished. Going Live with
Standard Access still limits who can connect. **Public mode** would require
a verified business portfolio, Tech Provider status and App Review for
Advanced Access, including a privacy policy and data-deletion and deauthorize
callbacks. Release 0 does not implement those callbacks.

## 2. Configure Facebook Login for Business

Under Settings, enable web OAuth and add this exact valid OAuth redirect URI
(no trailing slash):

```text
https://app.example.com/api/auth/callback
```

Under Configurations, create a configuration with variation **General**,
**System-user access token**, expiry **Never**, and **Instagram account**
as the asset. Enable these permissions in the Instagram use case and select
exactly these four in the configuration, clearing any extra selections.

- `instagram_basic`
- `instagram_manage_messages`
- `instagram_manage_comments`
- `instagram_manage_engagement`

Save its configuration ID as `META_LOGIN_CONFIG_ID`. The permissions on
each issued token come from the configuration at sign-in. If you change
permissions, update the configuration too, then sign in again for each
affected Business connection. Existing tokens keep their previous grants.

## 3. Connect webhooks

Generate a private random `WEBHOOK_VERIFY_TOKEN` and [start DMChat](self-hosting.md).
Check that `https://app.example.com/healthz` returns `ok` before verifying.

In Webhooks, select **Instagram** and enter
`https://app.example.com/webhooks/instagram` as the callback URL. Enter
the same `WEBHOOK_VERIFY_TOKEN` as the verify token. Verify and save, then
subscribe to all five fields.

```text
comments, messages, messaging_postbacks, messaging_referral, messaging_seen
```

Meta verifies the endpoint by GET and delivers signed events by POST.
Keep the request body intact for signature verification with `META_APP_SECRET`.
The dashboard selects fields for the app. DMChat separately subscribes each
shared Instagram account via `POST /<IG_ID>/subscribed_apps` at every sign-in.

## 4. Check the connection

Open DMChat at the public origin, sign in, choose the portfolio and share
all intended Instagram accounts. Confirm each appears in the Account switcher.
Sharing fewer Instagram accounts on a later sign-in disconnects omitted
Accounts for that portfolio.

Send a message from another Instagram account. Compare the result before
and after the message without printing any personal data.

```sh
docker compose --env-file .env.self-host -f compose.self-host.yml exec postgres psql -U dmchat_app -d dmchat -c 'SELECT count(*) FROM raw_event'
```

If sign-in fails, check the exact redirect URI, tester acceptance and
configuration ID. If verification succeeds but no events arrive, check the
fields, sign in again and inspect the API logs for subscription errors.
