# Reproducible build/test environment (Linux). Source is bind-mounted, target/ and the cargo
# registry live in named volumes so Windows file-system overhead does not hit the build.
FROM rust:1.87-bookworm
RUN rustup component add clippy rustfmt \
 && apt-get update \
 && apt-get install -y --no-install-recommends cmake clang pkg-config python3 \
 && rm -rf /var/lib/apt/lists/*
ENV CARGO_TARGET_DIR=/cargo-target CARGO_HOME=/cargo-home
WORKDIR /work
