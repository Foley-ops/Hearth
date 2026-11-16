# Hearth self-hosted server: one container, data in a volume.
#   docker build -t hearth .
#   docker compose up -d        (see docker-compose.yml)

# 1. Web UI
FROM node:24-bookworm-slim AS web
WORKDIR /src/web
COPY web/package.json web/package-lock.json ./
RUN npm ci
COPY web/ ./
RUN npm run build

# 2. Server and CLI
FROM rust:1.99.1-bookworm AS server
WORKDIR /src
COPY Cargo.toml Cargo.lock rust-toolchain.toml rustfmt.toml ./
COPY crates/ crates/
COPY packs/ packs/
COPY feeds/public.key feeds/public.key
RUN cargo build --release -p hearth-server -p hearth-cli

# 3. Runtime
FROM debian:bookworm-slim AS runtime
# A system user gets no home directory, so /data is made here and owned by hearth; otherwise
# the volume starts root-owned and the server cannot create its database (found by CI).
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates tzdata \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --home /data hearth \
    && install -d -o hearth -g hearth -m 0700 /data
COPY --from=server /src/target/release/hearth-server /usr/local/bin/hearth-server
COPY --from=server /src/target/release/hearth-cli /usr/local/bin/hearth-cli
COPY --from=web /src/web/dist /app/web
# AGPL-3.0-or-later: the license travels with the binaries (ADR-165).
COPY LICENSE /usr/share/doc/hearth/LICENSE
ENV HEARTH_SERVER_BIND=0.0.0.0 \
    HEARTH_SERVER_PORT=8737 \
    HEARTH_STORAGE_DATA_DIR=/data \
    HEARTH_WEB_DIR=/app/web
VOLUME ["/data"]
EXPOSE 8737
USER hearth
HEALTHCHECK --interval=30s --timeout=5s CMD ["/bin/sh", "-c", "exec 3<>/dev/tcp/127.0.0.1/8737"]
ENTRYPOINT ["/usr/local/bin/hearth-server"]
