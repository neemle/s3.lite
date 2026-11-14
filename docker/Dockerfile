# s3.lite (Rust port) container image.
#   docker build -f docker/Dockerfile -t s3.lite .
#   docker run -p 9000:9000 -p 9001:9001 -v s3lite-data:/data -e MINIO_ROOT_USER=admin -e MINIO_ROOT_PASSWORD=change-me-please s3.lite
# Drop-in for the s3.lite / s3.lite (Go) image: same port, same /data volume, same MINIO_* environment, same
# `server /data` arguments. Build context: the repository root (docker/Dockerfile.dockerignore trims it).

# ---- Angular console (served by the embedded console listener on :9001) ----
FROM node:22-bookworm-slim AS console
WORKDIR /ng
COPY web/ng/package.json web/ng/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY web/ng/ ./
RUN npx ng build

# ---- server binary ----
FROM rust:1.87-bookworm AS build
RUN apt-get update \
 && apt-get install -y --no-install-recommends cmake clang pkg-config \
 && rm -rf /var/lib/apt/lists/*
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY .cargo .cargo
COPY src src
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked --bin s3lite \
 && install -D -m 0755 target/release/s3lite /out/s3lite

# ---- runtime ----
FROM debian:bookworm-slim

LABEL org.opencontainers.image.title="s3.lite" \
      org.opencontainers.image.description="S3-Interface Libre Object Storage (Rust port)" \
      org.opencontainers.image.licenses="AGPL-3.0-or-later"

# CA roots for outbound TLS (KMS, OIDC, replication targets, tiers). Nothing else is needed: the health check is the
# binary itself (`s3lite healthcheck`), so there is no curl/shell dependency.
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates \
 && rm -rf /var/lib/apt/lists/* \
 && mkdir -p /data /licenses && chmod 0777 /data

# Same secret-file convention as the Go image: MINIO_ROOT_USER_FILE=access_key means /run/secrets/access_key
# (docker/kubernetes secrets), resolved by the server itself at startup. MINIO_CONSOLE_ADDRESS pins the console to the
# EXPOSEd port 9001 (without it the console listens on a random port, as in the Go image).
ENV MINIO_ACCESS_KEY_FILE=access_key \
    MINIO_SECRET_KEY_FILE=secret_key \
    MINIO_ROOT_USER_FILE=access_key \
    MINIO_ROOT_PASSWORD_FILE=secret_key \
    MINIO_KMS_SECRET_KEY_FILE=kms_master_key \
    MINIO_CONFIG_ENV_FILE=config.env \
    S3LITE_CONSOLE_DIR=/usr/share/s3lite/console \
    HOME=/tmp

COPY --from=build /out/s3lite /usr/bin/s3lite
COPY --from=console /ng/dist/s3lite-console/browser /usr/share/s3lite/console
COPY LICENSE NOTICE /licenses/

EXPOSE 9000 9001
VOLUME ["/data"]

# `ready` (not `live`) so Docker health feeds start-order gating; identical unless KMS/etcd are configured.
HEALTHCHECK --interval=30s --timeout=10s --start-period=2m --start-interval=2s --retries=3 \
  CMD ["/usr/bin/s3lite", "healthcheck", "ready"]

# Run as root by default (the volume of the s3.lite container being replaced is usually root-owned);
# `docker run --user 1000:1000` works for volumes owned by that user.
ENTRYPOINT ["/usr/bin/s3lite"]
CMD ["server", "/data"]
