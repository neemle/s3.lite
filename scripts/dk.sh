#!/usr/bin/env bash
# Run a command inside the dev container: scripts/dk.sh cargo check
# Image: silo-dev (docker build -f docker/dev.Dockerfile -t silo-dev docker). Parallel agents set S3LITE_TARGET_VOL=<own volume> (the older SILO_TARGET_VOL still works).
set -euo pipefail
cd "$(dirname "$0")/.."
SRC="$PWD"; if command -v cygpath >/dev/null 2>&1; then SRC="$(cygpath -w "$PWD")"; fi
export MSYS_NO_PATHCONV=1
# S3LITE_TARGET_SUBDIR=<name>: a private cargo target dir /cargo-target/<name> inside the shared volume (no cargo file-lock waits between parallel agents; no new volume).
TGT=/cargo-target; if [ -n "${S3LITE_TARGET_SUBDIR:-}" ]; then TGT="/cargo-target/${S3LITE_TARGET_SUBDIR}"; fi
exec docker run --rm -i -v "$SRC:/work" -v "${S3LITE_TARGET_VOL:-${SILO_TARGET_VOL:-silo-target}}:/cargo-target" -v silo-cargo:/cargo-home \
  -e CARGO_TARGET_DIR="$TGT" -e CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-12}" silo-dev "$@"
