FROM node:24.24.0-bookworm-slim@sha256:57701ab7c5e907b8a28c043c4ae5dad66156fc2016bc05602f07d688cf2c0202 AS web
WORKDIR /web
COPY web/package*.json ./
RUN npm ci
COPY web/ ./
RUN npm run build

FROM caddy:2.11.9-alpine@sha256:003a97808e781aa9f7e75cc2f43d34d461099031faf5e20faefb9f61126836f0 AS proxy
COPY Caddyfile /etc/caddy/Caddyfile
COPY --from=web /web/dist /srv

FROM rust:1.100.1-bookworm@sha256:ee8a3230f0354f37138a93947f3e75893448215e160623e125340aa2da114b1d AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates/ crates/
# Templates are embedded into the binaries at compile time (ADR-0010).
COPY templates/ templates/
# Refresh local sources even when an older checkout reuses this dependency cache.
ARG TARGETARCH
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,id=dmchat-target-${TARGETARCH},target=/src/target,sharing=locked \
    find crates templates -type f -exec touch {} + && \
    cargo build --release --locked --bin api --bin worker --bin migrate && \
    install -s target/release/api target/release/worker target/release/migrate /usr/local/bin/

FROM debian:bookworm-20261218-slim@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c
COPY --from=build /usr/local/bin/api /usr/local/bin/worker /usr/local/bin/migrate /usr/local/bin/
COPY --from=web /web/dist /web/dist
USER 65532:65532
CMD ["api"]
