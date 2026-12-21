#!/bin/sh
set -eu
export COMPOSE_FILE=compose.self-host.yml COMPOSE_PROJECT_NAME=dmchat-smoke-$$
export PUBLIC_URL=https://localhost META_APP_ID=synthetic META_LOGIN_CONFIG_ID=synthetic
for name in APP_DB_PASSWORD MIGRATOR_DB_PASSWORD POSTGRES_PASSWORD META_APP_SECRET WEBHOOK_VERIFY_TOKEN TOKEN_ENCRYPTION_KEY; do
    export "$name=$(openssl rand -hex 32)"
done

compose() {
    docker compose --env-file /dev/null "$@"
}

cleanup() {
    compose down -v --rmi local
    # Some Compose versions keep explicitly tagged images.
    if docker image inspect "$COMPOSE_PROJECT_NAME-app" >/dev/null 2>&1; then
        docker image rm "$COMPOSE_PROJECT_NAME-app"
    fi
}
trap cleanup EXIT
compose build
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
compose up -d --wait
echo "Testing $PUBLIC_URL"
# Only this loopback test uses Caddy's untrusted local CA.
request() {
    curl --retry 15 --retry-delay 1 --retry-all-errors -kfsS "$PUBLIC_URL$1"
}
test "$(request /healthz)" = ok
request / | grep -q '<title>DMChat</title>'
test "$(request "/webhooks/instagram?hub.mode=subscribe&hub.verify_token=$WEBHOOK_VERIFY_TOKEN&hub.challenge=42")" = 42
test "$(curl -ksS -o /dev/null -w '%{http_code}' "$PUBLIC_URL/api/auth/start")" = 303
test "$(curl -ksS -X POST -o /dev/null -w '%{http_code}' "$PUBLIC_URL/webhooks/instagram")" = 401
# The migrator owns the migrated schema; the runtime role owns nothing.
compose exec -T postgres psql -U postgres -d dmchat -Atc \
    "SELECT rolname FROM pg_roles WHERE rolname = 'dmchat_app' AND NOT (rolsuper OR rolbypassrls OR rolcreatedb) AND NOT EXISTS (SELECT FROM pg_class WHERE relowner = pg_roles.oid) AND EXISTS (SELECT FROM _sqlx_migrations WHERE success) AND (SELECT tableowner FROM pg_tables WHERE tablename = 'automation') = 'dmchat_migrator'" | grep -qx dmchat_app
test "$(docker inspect -f '{{.State.ExitCode}}' "$(compose ps -aq migrate)")" = 0
compose logs worker | grep -q 'worker started'
