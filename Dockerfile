FROM node:24-bookworm-slim AS web
WORKDIR /web
COPY web/package*.json ./
RUN npm ci
COPY web/ ./
RUN npm run build

FROM caddy:2-alpine AS proxy
COPY Caddyfile /etc/caddy/Caddyfile
COPY --from=web /web/dist /srv

FROM rust:1-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates/ crates/
RUN cargo build --release --locked --bin api --bin worker && strip target/release/api target/release/worker

FROM debian:bookworm-slim
COPY --from=build /src/target/release/api /src/target/release/worker /usr/local/bin/
COPY --from=web /web/dist /web/dist
USER 65532:65532
CMD ["api"]
