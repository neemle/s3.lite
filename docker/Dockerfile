# s3.lite (Rust port) container image.
#   docker build -f docker/Dockerfile -t s3.lite .
#   docker run -p 9000:9000 -v s3lite-data:/data -e S3LITE_ROOT_USER=admin -e S3LITE_ROOT_PASSWORD=change-me-please s3.lite
# Variables are spelled S3LITE_*; no other vendor's variable names are read. Without S3LITE_ROOT_USER the server runs with
# the public default credentials. To take over the drives of an original server, set VENDOR_COMPAT to its vendor name (it
# selects the names of stored data only) and give the root credentials again as S3LITE_ROOT_USER / S3LITE_ROOT_PASSWORD.
# Same port, /data volume and `server /data` arguments. Build context: the repository root (docker/Dockerfile.dockerignore
# trims it).

# ---- web console (the Angular front end that the server serves under /_console/) ----
FROM node:22-bookworm-slim AS console
WORKDIR /web
COPY frontend/package.json frontend/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY frontend/angular.json frontend/tsconfig*.json ./
COPY frontend/public public
COPY frontend/src src
RUN npm run build

# ---- server binary ----
# The toolchain is the one of docker/dev.Dockerfile (workspace rust-version 1.100). cmake and clang build aws-lc, protoc
# (with the well-known-types include tree) builds the gRPC stubs of s3lite-sitepb and etcd-client.
FROM rust:1.100.0-bookworm AS build
RUN apt-get update \
 && apt-get install -y --no-install-recommends cmake clang pkg-config protobuf-compiler libprotobuf-dev \
 && rm -rf /var/lib/apt/lists/*
ENV PROTOC=/usr/bin/protoc PROTOC_INCLUDE=/usr/include
WORKDIR /src
# The workspace is the root package (src/main.rs, a binary) plus every crate under crates/: all of it is the build context.
COPY Cargo.toml Cargo.lock ./
COPY .cargo .cargo
COPY crates crates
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

# Secret-file convention: a *_FILE variable of the root user or password set to access_key means /run/secrets/access_key
# (docker/kubernetes secrets), resolved by the server itself at startup.
ENV SILO_ACCESS_KEY_FILE=access_key \
    SILO_SECRET_KEY_FILE=secret_key \
    SILO_ROOT_USER_FILE=access_key \
    SILO_ROOT_PASSWORD_FILE=secret_key \
    SILO_KMS_SECRET_KEY_FILE=kms_master_key \
    SILO_CONFIG_ENV_FILE=config.env \
    S3LITE_CONSOLE_DIR=/usr/share/s3lite/console \
    HOME=/tmp

COPY --from=build /out/s3lite /usr/bin/s3lite
COPY --from=console /web/dist /usr/share/s3lite/console
COPY LICENSE NOTICE /licenses/

EXPOSE 9000
VOLUME ["/data"]

# `ready` (not `live`) so Docker health feeds start-order gating; identical unless KMS/etcd are configured.
HEALTHCHECK --interval=30s --timeout=10s --start-period=2m --start-interval=2s --retries=3 \
  CMD ["/usr/bin/s3lite", "healthcheck", "ready"]

# Run as root by default (the volume of the s3.lite container being replaced is usually root-owned);
# `docker run --user 1000:1000` works for volumes owned by that user.
ENTRYPOINT ["/usr/bin/s3lite"]
CMD ["server", "/data"]
