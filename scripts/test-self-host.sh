#!/bin/sh
# Run on an isolated Docker host with free ports 80 and 443.
set -eu
export COMPOSE_FILE=compose.self-host.yml COMPOSE_PROJECT_NAME=dmchat-smoke-$$
export PUBLIC_URL=https://localhost META_APP_ID=synthetic META_LOGIN_CONFIG_ID=synthetic
for name in APP_DB_PASSWORD POSTGRES_PASSWORD META_APP_SECRET WEBHOOK_VERIFY_TOKEN TOKEN_ENCRYPTION_KEY; do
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
compose up --build -d --wait
# Only this loopback test uses Caddy's untrusted local CA.
request() {
    curl --retry 15 --retry-delay 1 --retry-all-errors -kfsS "$PUBLIC_URL$1"
}
test "$(request /healthz)" = ok
request / | grep -q '<title>DMChat</title>'
test "$(request "/webhooks/instagram?hub.mode=subscribe&hub.verify_token=$WEBHOOK_VERIFY_TOKEN&hub.challenge=42")" = 42
test "$(curl -ksS -o /dev/null -w '%{http_code}' "$PUBLIC_URL/api/auth/start")" = 303
test "$(curl -ksS -X POST -o /dev/null -w '%{http_code}' "$PUBLIC_URL/webhooks/instagram")" = 401
compose exec -T postgres psql -U postgres -d dmchat -Atc \
    "SELECT rolname FROM pg_roles WHERE rolname = 'dmchat_app' AND NOT (rolsuper OR rolbypassrls OR rolcreatedb) AND EXISTS (SELECT FROM _sqlx_migrations WHERE success)" | grep -qx dmchat_app
compose logs worker | grep -q 'worker started'
