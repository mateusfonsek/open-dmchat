#!/bin/sh
# Starts the self-hosted stack and exercises it. Builds the images from this
# checkout, or tests the ones named by DMCHAT_IMAGE and DMCHAT_VERSION.
set -eu
export COMPOSE_PROJECT_NAME=dmchat-smoke-$$
export PUBLIC_URL=https://localhost META_APP_ID=synthetic META_LOGIN_CONFIG_ID=synthetic
for name in ACCESS_KEY APP_DB_PASSWORD MIGRATOR_DB_PASSWORD POSTGRES_PASSWORD META_APP_SECRET WEBHOOK_VERIFY_TOKEN TOKEN_ENCRYPTION_KEY; do
    export "$name=$(openssl rand -hex 32)"
done

compose() {
    docker compose --env-file /dev/null "$@"
}

scratch=$(mktemp -d)
cleanup() {
    rm -r "$scratch"
    compose down -v
    if [ -n "${folder:-}" ]; then
        rm -r "$folder"
    else
        docker image rm "$COMPOSE_PROJECT_NAME-app" "$COMPOSE_PROJECT_NAME-proxy"
    fi
}
trap cleanup EXIT
if [ -n "${DMCHAT_VERSION:-}" ]; then
    # Like an installation: a folder with nothing but the Compose file.
    folder=$(mktemp -d)
    cp compose.self-host.yml "$folder/compose.yml"
    cd "$folder"
else
    export COMPOSE_FILE=compose.self-host.yml:compose.build.yml
    compose build
fi
# Docker can assign HTTP directly. Pick HTTPS after the build because the
# API and Caddy both need its port in PUBLIC_URL before they start.
export PROXY_HTTP_PORT=0
PROXY_HTTPS_PORT=$(python3 - <<'PYTHON'
import socket

with socket.socket() as listener:
    listener.bind(("", 0))
    print(listener.getsockname()[1])
PYTHON
)
export PROXY_HTTPS_PORT PUBLIC_URL="https://localhost:$PROXY_HTTPS_PORT"
# Without a key nothing starts.
# In a subshell, because sh keeps variables set in front of a function.
if (export ACCESS_KEY=; compose config >/dev/null 2>&1); then
    echo "Compose accepted a missing access key" && exit 1
fi
compose up -d --wait
echo "Testing $PUBLIC_URL"
# Only this loopback test uses Caddy's untrusted local CA.
request() {
    curl --retry 15 --retry-delay 1 --retry-all-errors -kfsS "$PUBLIC_URL$1"
}
test "$(request /healthz)" = ok
request / | grep -q '<title>DMChat</title>'
test "$(request "/webhooks/instagram?hub.mode=subscribe&hub.verify_token=$WEBHOOK_VERIFY_TOKEN&hub.challenge=42")" = 42
# Pages and API answers each carry their own browser protections, once.
headers() {
    curl -ksS -o /dev/null -D - "$PUBLIC_URL$1" | tr -d '\r'
}
for page in / /automations /api/accounts; do
    headers "$page" >"$scratch/headers"
    for name in strict-transport-security content-security-policy x-frame-options x-content-type-options referrer-policy; do
        test "$(grep -c "^$name: " "$scratch/headers")" = 1
    done
done
headers / | grep -q "^content-security-policy: .*script-src 'self';"
# Locked until the access key is entered; then sign-in leads to Meta.
start() {
    curl -ksS -o /dev/null -w '%{redirect_url}' "$@" "$PUBLIC_URL/api/auth/start"
}
curl -ksS "$PUBLIC_URL/api/accounts" | grep -q access_key_required
test "$(start)" = "$PUBLIC_URL/"
access=$(printf '{"key":"%s"}' "$ACCESS_KEY" | curl -kfsS -o /dev/null -D - \
    -H 'Content-Type: application/json' -d @- "$PUBLIC_URL/api/access" |
    sed -n 's/^set-cookie: \(access=[^;]*\).*/\1/p')
start -H "Cookie: $access" | grep -q '^https://www.facebook.com/'
test "$(curl -ksS -X POST -o /dev/null -w '%{http_code}' "$PUBLIC_URL/webhooks/instagram")" = 401
# The migrator owns the migrated schema; the runtime role owns nothing.
compose exec -T postgres psql -U postgres -d dmchat -Atc \
    "SELECT rolname FROM pg_roles WHERE rolname = 'dmchat_app' AND NOT (rolsuper OR rolbypassrls OR rolcreatedb) AND NOT EXISTS (SELECT FROM pg_class WHERE relowner = pg_roles.oid) AND EXISTS (SELECT FROM _sqlx_migrations WHERE success) AND (SELECT tableowner FROM pg_tables WHERE tablename = 'automation') = 'dmchat_migrator'" | grep -qx dmchat_app
test "$(docker inspect -f '{{.State.ExitCode}}' "$(compose ps -aq migrate)")" = 0
compose logs worker | grep -q 'worker started'
