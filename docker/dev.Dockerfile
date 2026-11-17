# Reproducible build/test environment (Linux). Source is bind-mounted, target/ and the cargo
# registry live in named volumes so Windows file-system overhead does not hit the build.
FROM rust:1.100.0-bookworm
RUN rustup component add clippy rustfmt \
 && apt-get update \
 && apt-get install -y --no-install-recommends cmake clang pkg-config python3 protobuf-compiler \
 && rm -rf /var/lib/apt/lists/*
# Cargo tools are installed from crates.io source into the toolchain prefix (/usr/local/cargo/bin) because the silo-cargo
# volume mounted at /cargo-home hides anything under the CARGO_HOME set below: cargo-llvm-cov (per-crate coverage, DOS-78,
# rulebook 702.1; scripts/cov_run.sh), cargo-audit (RustSec advisories) and cargo-deny (licences/bans/sources). Build dir and
# registry are removed in the same layer (image growth = the binaries plus llvm-tools). Stable gives lines/functions/regions;
# branch coverage needs nightly (not installed).
RUN rustup component add llvm-tools-preview  && CARGO_TARGET_DIR=/tmp/tools-install cargo install --locked --root /usr/local/cargo       cargo-llvm-cov@0.9.1 cargo-audit@0.23.0 cargo-deny@0.21.0  && rm -rf /tmp/tools-install /usr/local/cargo/registry /usr/local/cargo/git
# protoc include tree (google/protobuf/*.proto, the well-known types) for the prost/tonic build scripts (etcd-client): the
# apt protobuf-compiler found above is protoc 3.21 and finds /usr/include relative to its binary; the variables make that explicit.
RUN apt-get update && apt-get install -y --no-install-recommends libprotobuf-dev && rm -rf /var/lib/apt/lists/*
ENV PROTOC=/usr/bin/protoc PROTOC_INCLUDE=/usr/include
ENV CARGO_TARGET_DIR=/cargo-target CARGO_HOME=/cargo-home
WORKDIR /work
