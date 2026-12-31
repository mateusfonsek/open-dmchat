# Self-host DMChat

To install DMChat, follow the [installation guide](install.md). This page is for
afterwards: updating, building your own images, and every setting.

## Settings and backups

No setting is part of an image: they are all in `.env`, on your server. Keep
that file private, and keep a copy of `TOKEN_ENCRYPTION_KEY` somewhere else,
apart from the Postgres backups. Losing it makes stored tokens unreadable, and
every Instagram account has to sign in again.

After editing `.env`, run `docker compose up -d --wait` again to apply it. If
something fails, look at `docker compose ps` and `docker compose logs --tail=100`.
Redact credentials and personal data before sharing diagnostics.

Only Caddy, the `proxy` service, publishes ports. It obtains and renews the HTTPS
certificate.

### Access key

DMChat asks for `ACCESS_KEY` before anything else, so that only people who have
it reach the interface. It opens the server and identifies nobody: each person
still signs in with Meta. To add one to an installation that has none, run this
in its folder, save the key in a password manager and start DMChat again:

```sh
echo "ACCESS_KEY=$(openssl rand -hex 32)" >> .env
grep ^ACCESS_KEY= .env
docker compose up -d --wait
```

- A browser remembers the key for 30 days. **Sign out** makes it forget.
- To take access back, replace the value and start DMChat again: every browser
  has to enter the new key. Automations keep running.
- The key needs at least 32 characters. Without a valid one DMChat does not
  start: Compose refuses before it touches any container, so the version that is
  running goes on.
- Attempts are not limited, because a generated key cannot be guessed. Do not
  replace it with a password of your own.
- It protects the interface. Automations of accounts connected earlier keep
  running.

`ACCESS_KEY_REQUIRED=false` turns it off. Leave `ACCESS_KEY` in the file: Compose
still asks for a value, and DMChat ignores it. Anyone who has the address can then sign
in and use your server, as far as your Meta app lets them. Do that only for an
installation meant to be open.

### Update

Back up Postgres and read the [changelog](../CHANGELOG.md), then download the
new version's `compose.yml` over the old one and start it. Keep your `.env`.

```sh
docker compose exec -T postgres pg_dump -U postgres -Fc dmchat > dmchat-$(date +%F).dump
curl -fsSLo compose.yml https://raw.githubusercontent.com/mateusfonsek/open-dmchat/vX.Y.Z/compose.self-host.yml
docker compose up -d --wait
```

### Build from a checkout instead

To run your own changes, use `compose.build.yml` on top of the same file. An
installation made this way, like every one before 0.2.1, shares its volumes
with the ready-made images: to switch, copy `.env.self-host` to `.env` in the
new folder and start it there.

```sh
cp -n .env.self-host.example .env.self-host
docker compose --env-file .env.self-host -f compose.self-host.yml -f compose.build.yml up -d --build --wait
```

### Database roles

On an empty database volume, Postgres creates the database and two roles
without superuser, BYPASSRLS or CREATEDB (`configs` in the
[Compose file](../compose.self-host.yml)):

- `dmchat_migrator` owns the database schema. The one-shot `migrate` service
  runs the image's `migrate` command with it, applies pending migrations and
  exits.
- `dmchat_app` is the runtime role of the API and worker. Migrations grant it
  reading and writing rows, including on tables added by later migrations,
  and deleting only where the application deletes. It owns nothing, so it
  cannot alter tables, switch row-level security off or create objects. Both
  binaries refuse to start with a role that could, directly or through a role
  it is a member of, or that holds `TRUNCATE` or `TRIGGER` on a table (row-level
  security does not cover them). They also refuse while a migration is not
  applied yet.

The API and worker start only after `migrate` succeeds. The database and Caddy
certificates persist across restarts. Editing passwords in the file alone
cannot change existing database roles. Rotate them in Postgres as well.
Avoid `down -v` unless you intend to erase the volumes.

### Upgrading a database created before the role split

Earlier versions ran the API and worker as the owner of the schema. Before the
first update past that change, add `MIGRATOR_DB_PASSWORD` to `.env.self-host`,
then hand the schema to the new migrator role once:

```sh
docker compose --env-file .env.self-host -f compose.self-host.yml up -d --wait postgres
docker compose --env-file .env.self-host -f compose.self-host.yml exec -T postgres \
  psql -U postgres -d dmchat -v ON_ERROR_STOP=1 <<'SQL'
\getenv migrator_password MIGRATOR_DB_PASSWORD
CREATE ROLE dmchat_migrator LOGIN NOSUPERUSER NOBYPASSRLS NOCREATEDB PASSWORD :'migrator_password';
REASSIGN OWNED BY dmchat_app TO dmchat_migrator;
REVOKE CREATE ON SCHEMA public FROM PUBLIC;
SQL
```

Then start DMChat as usual.

## Environment reference

The binaries read process variables first and load missing values from
`.env` when present. In a checkout, `--env-file .env.self-host` keeps deployment
settings separate from the development `.env`. Compose passes only the settings
listed in [the deployment file](../compose.self-host.yml). A dash means
there is no default. CI checks variable names with
`python3 scripts/check-env-docs.py`.

| Variable | Required by | Default | Purpose |
|---|---|---|---|
| `DATABASE_URL` | API and worker | — | Postgres URI for the runtime role `dmchat_app`. Compose constructs it internally. |
| `MIGRATION_DATABASE_URL` | `migrate` | — | Postgres URI for the migrator role `dmchat_migrator`, owner of the schema. Compose constructs it internally. |
| `POSTGRES_PASSWORD` | Self-host Compose | — | Initial Postgres administrator password. |
| `MIGRATOR_DB_PASSWORD` | Self-host Compose | — | Initial password of `dmchat_migrator`. Use hex so it is safe in a URI. |
| `APP_DB_PASSWORD` | Self-host Compose | — | Initial password of the runtime role `dmchat_app`. Use hex so it is safe in a URI. |
| `PUBLIC_URL` | API and proxy | — | External origin, e.g. `https://app.example.com`, without path or trailing slash. Determines the OAuth callback. |
| `DMCHAT_VERSION` | Self-host Compose | the file's own version | Version of the images. Each Compose file already names its own; prefer downloading the matching file. |
| `DMCHAT_IMAGE` | Self-host Compose | the published image | Another registry's copy of the images. The proxy adds `-proxy`. |
| `PROXY_HTTP_PORT` | Self-host Compose | `80` | Host port forwarded to Caddy's HTTP listener on port 80. |
| `PROXY_HTTPS_PORT` | Self-host Compose | `443` | HTTPS port on both the host and Caddy. Include the same port in `PUBLIC_URL` when changing it, e.g. `https://app.example.com:8443` for `8443`. |
| `META_APP_ID` | API | — | Deployment's Meta app ID. |
| `META_APP_SECRET` | API | — | OAuth exchange, state signing and webhook signature verification. |
| `META_LOGIN_CONFIG_ID` | API | — | Facebook Login for Business configuration ID. |
| `WEBHOOK_VERIFY_TOKEN` | API | — | Random value shared with Meta for callback verification. |
| `TOKEN_ENCRYPTION_KEY` | API, worker | — | Persistent 32-byte key encoded as 64 hex digits for Instagram tokens at rest. The worker decrypts tokens to send messages, so both must share it. |
| `ACCESS_KEY` | API, unless turned off | — | The [access key](#access-key), at least 32 characters. |
| `ACCESS_KEY_REQUIRED` | Optional, API | `true` | Set `false` to let anyone who has the address in. |
| `COOKIE_SECURE` | Optional, API | `true` | Set false only for loopback HTTP. Compose keeps the secure default. |
| `API_BIND_ADDR` | Optional, API | `0.0.0.0:8080` | Listener address. Compose uses this default for the proxy. |
| `INSTAGRAM_SEND_INTERVAL_MS` | Optional, worker | `5000` | Milliseconds to replenish one Graph call per Instagram account. Use a positive integer. |
| `INSTAGRAM_SEND_BURST` | Optional, worker | `5` | Maximum immediate calls after idle time (1–65535). Set to 1 for strict spacing. |
| `INSTAGRAM_THROTTLE_BUDGET_SECS` | Optional, worker | `3600` | Seconds a throttled message keeps backing off before it fails. Meta's rate limits use rolling windows of up to an hour. |
| `WORKER_POLL_INTERVAL_MS` | Optional, worker | `1000` | Milliseconds to wait when the queue is empty. |
| `RUST_LOG` | Optional, both | `info` | Tracing filter. |

### Delivery guarantees

Postgres shares each Instagram account's send schedule across workers. Use
the same interval and burst size on every worker. By default an idle account
can immediately like a comment, post a public reply, send a private reply,
check follow status on a tap and send the next message. Sustained traffic
then gets one call every five seconds. Tune these defaults with testers.
Account and app cooldowns override available calls. Each affected account
can make just one call when the pause ends, with no saved burst.

When Instagram throttles a send or follow status lookup, the worker pauses
both for that Instagram account. The pause lasts for the longest positive
`estimated_time_to_regain_access` in `X-Business-Use-Case-Usage` (minutes),
capped at 24 hours. Without a valid estimate the pause starts at 30 seconds
and doubles up to 15 minutes. The account resumes at half speed for one more
interval of the same length.

Graph code 4 also pauses all Instagram accounts using the exponential
backoff. The business estimate applies only to the affected account because
`X-App-Usage` reports percentages without a retry time.

Each message's first throttled response starts its own
`INSTAGRAM_THROTTLE_BUDGET_SECS` clock (one hour by default). Waiting in
line before that response costs no budget. If a shared pause extends past
the deadline, the message gets its final attempt once the pause ends.
Another throttle then fails the message and renews the shared pause.
Follow status lookups keep their five-attempt limit.

Server errors and failures to reach Meta allow five attempts in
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

Use the published image, `ghcr.io/mateusfonsek/open-dmchat:<version>`, named
`dmchat` below, or build it with `docker build -t dmchat .`. Create the two
roles as in the [Compose file](../compose.self-host.yml) (`configs`), with the
migrator owning the database. On every update, first run
`docker run --env-file ../dmchat-migrate.env dmchat migrate` with
`MIGRATION_DATABASE_URL`, then
`docker run --env-file ../dmchat.env dmchat api`
and `docker run --env-file ../dmchat.env dmchat worker` with the required
binary settings above, including a reachable `DATABASE_URL` for the runtime
role. Keep the migrator credentials out of the runtime file. Protect both
files outside the checkout. The default command is `api`. Attach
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
See the [Caddy example](../Caddyfile), and send the same security headers
with the pages. Keep the `Host` header the browser sent.

The front end and API must share a registrable domain because the session
cookie is HttpOnly, Secure and SameSite=Lax. For example, `app.example.com`
and `api.example.com` share `example.com`, but separate origins also require
credentialed CORS and client configuration. Use one origin with the supplied
front end, which requests relative paths. Sessions end after 30 days
without use and 90 days after the sign-in, and OAuth state expires after 10 minutes.

## Local development with any HTTPS tunnel

Follow the [development instructions](development.md) for the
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
