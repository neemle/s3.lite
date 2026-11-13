#!/usr/bin/env bash
# Run a command inside the dev container: scripts/dk.sh cargo check
# Image: silo-dev (docker build -f docker/dev.Dockerfile -t silo-dev docker). Parallel agents set SILO_TARGET_VOL=<own volume>.
set -euo pipefail
cd "$(dirname "$0")/.."
SRC="$PWD"; if command -v cygpath >/dev/null 2>&1; then SRC="$(cygpath -w "$PWD")"; fi
export MSYS_NO_PATHCONV=1
exec docker run --rm -i -v "$SRC:/work" -v "${SILO_TARGET_VOL:-silo-target}:/cargo-target" -v silo-cargo:/cargo-home \
  -e CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-12}" silo-dev "$@"
