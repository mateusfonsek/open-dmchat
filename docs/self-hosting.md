# Self-host DMChat

## Deploy on one host

Use Docker with Compose v2.20 or newer. Point a DNS name such as
`app.example.com` at the host and allow inbound TCP ports 80 and 443.
Caddy obtains and renews the HTTPS certificate. Only Caddy publishes ports.

1. From the repository root, run `umask 077` and
   `cp -n .env.self-host.example .env.self-host` on first install.
2. Set `PUBLIC_URL` to the HTTPS origin. Complete steps 1–2 of the
   [Meta app guide](meta-app-setup.md) for the three Meta settings.
3. Run `openssl rand -hex 32` four times. Assign a different result to each
   remaining blank variable. Keep the file private and back up the encryption
   key separately from Postgres. Losing it makes stored tokens unreadable.
4. Start the stack and check the API and web app.

```sh
docker compose --env-file .env.self-host -f compose.self-host.yml up -d --build --wait
docker compose --env-file .env.self-host -f compose.self-host.yml ps
curl -fsS https://app.example.com/healthz
```

Wait for certificate issuance and check for `ok`. Visit the same origin in
a browser and finish [webhook setup and sign-in](meta-app-setup.md#3-connect-webhooks).
If startup fails, inspect `docker compose --env-file .env.self-host -f compose.self-host.yml logs --tail=100`
locally. Redact credentials and personal data before sharing diagnostics.

On an empty database volume, Postgres creates the database and runs
[`self-host-role.sql`](../scripts/self-host-role.sql). The application owns
the database as `dmchat_app`, without superuser, BYPASSRLS or CREATEDB.
Both binaries apply pending migrations on startup. The database and Caddy
certificates persist across restarts. Back up Postgres before updating, then
repeat the build and start command. Editing passwords in the file alone
cannot change existing database roles. Rotate them in Postgres as well.
Avoid `down -v` unless you intend to erase the volumes.

## Environment reference

The binaries read process variables first and load missing values from
`.env` when present. For self-hosting, `--env-file .env.self-host` keeps deployment
settings separate from the development `.env`. Compose passes only the settings
listed in [the deployment file](../compose.self-host.yml). A dash means
there is no default. CI checks variable names with
`python3 scripts/check-env-docs.py`.

| Variable | Required by | Default | Purpose |
|---|---|---|---|
| `DATABASE_URL` | API and worker | — | Postgres URI for the restricted role. Compose constructs it internally. |
| `POSTGRES_PASSWORD` | Self-host Compose | — | Initial Postgres administrator password. |
| `APP_DB_PASSWORD` | Self-host Compose | — | Initial application password. Use hex so it is safe in a URI. |
| `PUBLIC_URL` | API and proxy | — | External origin, e.g. `https://app.example.com`, without path or trailing slash. Determines the OAuth callback. |
| `META_APP_ID` | API | — | Deployment's Meta app ID. |
| `META_APP_SECRET` | API | — | OAuth exchange, state signing and webhook signature verification. |
| `META_LOGIN_CONFIG_ID` | API | — | Facebook Login for Business configuration ID. |
| `WEBHOOK_VERIFY_TOKEN` | API | — | Random value shared with Meta for callback verification. |
| `TOKEN_ENCRYPTION_KEY` | API, worker | — | Persistent 32-byte key encoded as 64 hex digits for Instagram tokens at rest. The worker decrypts tokens to send messages, so both must share it. |
| `COOKIE_SECURE` | Optional, API | `true` | Set false only for loopback HTTP. Compose keeps the secure default. |
| `API_BIND_ADDR` | Optional, API | `0.0.0.0:8080` | Listener address. Compose uses this default for the proxy. |
| `INSTAGRAM_SEND_INTERVAL_MS` | Optional, worker | `5000` | Minimum milliseconds between send attempts per Instagram account. Use a positive integer and the same setting on every worker. |
| `INSTAGRAM_THROTTLE_BUDGET_SECS` | Optional, worker | `3600` | Seconds a throttled message keeps backing off (30 s doubling up to 15 min between tries) before it fails. Meta's rate limits use rolling windows of up to an hour. |
| `WORKER_POLL_INTERVAL_MS` | Optional, worker | `1000` | Milliseconds to wait when the queue is empty. |
| `RUST_LOG` | Optional, both | `info` | Tracing filter. |

### Delivery guarantees

Postgres shares each Instagram account's send schedule across workers. The
five-second default is a conservative starting point. Tune it with testers.
Throttling holds that account's sends and backs the message off by 30
seconds, doubling up to 15 minutes, until `INSTAGRAM_THROTTLE_BUDGET_SECS`
(one hour by default) has passed; the account then sends at half speed for a
while. App-wide throttling (Graph code 4) holds sends of every Instagram
account. Server errors and failures to reach Meta allow five attempts in
total, with waits of 10, 20, 40 and 80 seconds, subject to the account's
interval. Sends to one contact on one Instagram account keep their order
through every wait. A broken Business connection pauses queued sends for its
Accounts until a new sign-in restores access; a message that breaks it again
after that sign-in fails instead of pausing the connection a second time.

Each Account has a unique key for each logical message. The worker commits
`sending` before HTTP. If it crashes before recording the result or loses
the response, it records an unknown delivery as failed and skips replay.
This favors at-most-once delivery for ambiguous outcomes. Failures known to
happen before transmission (no connection to Meta, a database error while
preparing the request) release the message for a retry instead. A crash of
the worker process before transmission can still lose a message. Explicit temporary rejections are retried,
so a server that delivers a message and then returns a server error can
still cause a duplicate. There is no end-to-end exactly-once guarantee.

## Run the image and static files separately

Build with `docker build -t dmchat .`. Run `docker run --env-file ../dmchat.env dmchat api`
or `docker run --env-file ../dmchat.env dmchat worker` with the required
binary settings above, including a reachable `DATABASE_URL`. Protect the
runtime file outside the checkout. The default command is `api`. Attach
the API to the proxy network on port 8080. Extract the static build with

```sh
container=$(docker create dmchat)
docker cp "$container:/web/dist" ./dist
docker rm "$container"
```

Alternatively run `npm ci && npm run build` in `web/` with Node.js 24.
Serve the resulting files at the origin root with `index.html` as the
fallback. Route `/api`, `/api/*`, `/healthz` and `/webhooks/instagram` to
the API first, preserving paths, queries, headers, methods and bodies.
See the [Caddy example](../Caddyfile).

The front end and API must share a registrable domain because the session
cookie is HttpOnly, Secure and SameSite=Lax. For example, `app.example.com`
and `api.example.com` share `example.com`, but separate origins also require
credentialed CORS and client configuration. Use one origin with the supplied
front end, which requests relative paths. Sessions last 30 days and OAuth
state expires after 10 minutes.

## Local development with any HTTPS tunnel

Follow the [development instructions](../README.md#development) for the
local Postgres database. Vite proxies `/api` during ordinary UI development.
To test both the redirect and webhooks, expose a single local reverse proxy
through the tunnel. For example, build the static files as above and run
Caddy from the repository root using this local Caddyfile.

```caddyfile
:8090 {
    bind 127.0.0.1
    @backend path /api /api/* /webhooks/instagram /healthz
    handle @backend {
        reverse_proxy 127.0.0.1:8080
    }
    handle {
        root * web/dist
        try_files {path} /index.html
        file_server
    }
}
```

Point the tunnel at `http://127.0.0.1:8090`. Set `PUBLIC_URL` to the tunnel's
HTTPS origin and `COOKIE_SECURE=true` in the development `.env`. Restart the
API and register both URLs in the [Meta app](meta-app-setup.md) using this
origin. Start sign-in from the tunnel URL so the browser returns the state
cookie. Repeat these changes whenever the tunnel hostname changes.
