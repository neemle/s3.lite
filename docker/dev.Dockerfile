# Reproducible build/test environment (Linux). Source is bind-mounted, target/ and the cargo
# registry live in named volumes so Windows file-system overhead does not hit the build.
FROM rust:1.87-bookworm
RUN rustup component add clippy rustfmt \
 && apt-get update \
 && apt-get install -y --no-install-recommends cmake clang pkg-config python3 \
 && rm -rf /var/lib/apt/lists/*
# Per-crate coverage (DOS-78, rulebook 702.1; scripts/cov_run.sh). cargo-llvm-cov is installed from crates.io source
# into the toolchain prefix (/usr/local/cargo/bin) because the silo-cargo volume mounted at /cargo-home hides anything
# under the CARGO_HOME set below. Build dir and registry are removed in the same layer (image growth = the binary
# plus llvm-tools). Stable gives lines/functions/regions; branch coverage needs nightly (not installed).
RUN rustup component add llvm-tools-preview \
 && CARGO_TARGET_DIR=/tmp/cov-install cargo install cargo-llvm-cov --locked --version 0.9.1 --root /usr/local/cargo \
 && rm -rf /tmp/cov-install /usr/local/cargo/registry /usr/local/cargo/git
ENV CARGO_TARGET_DIR=/cargo-target CARGO_HOME=/cargo-home
WORKDIR /work
