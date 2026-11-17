#!/usr/bin/env bash
# Run a command inside the dev container: scripts/dk.sh cargo check
# Image: silo-dev (docker build -f docker/dev.Dockerfile -t silo-dev docker). Parallel agents set S3LITE_TARGET_VOL=<own volume> (the older SILO_TARGET_VOL still works). S3LITE_DEV_IMAGE=<tag> picks another dev image (default silo-dev).
set -euo pipefail
cd "$(dirname "$0")/.."
SRC="$PWD"; if command -v cygpath >/dev/null 2>&1; then SRC="$(cygpath -w "$PWD")"; fi
export MSYS_NO_PATHCONV=1
# S3LITE_TARGET_SUBDIR=<name>: a private cargo target dir /cargo-target/<name> inside the shared volume (no cargo file-lock waits between parallel agents; no new volume).
TGT=/cargo-target; if [ -n "${S3LITE_TARGET_SUBDIR:-}" ]; then TGT="/cargo-target/${S3LITE_TARGET_SUBDIR}"; fi
exec docker run --rm -i --ulimit nofile=1048576:1048576 ${S3LITE_TMPFS_SIZE:+--tmpfs /tmp:exec,mode=1777,size=$S3LITE_TMPFS_SIZE} ${S3LITE_BLKIO_DEV:+--device-write-bps $S3LITE_BLKIO_DEV:${S3LITE_BLKIO_WBPS:-40mb} --device-write-iops $S3LITE_BLKIO_DEV:${S3LITE_BLKIO_WIOPS:-800} --device-read-iops $S3LITE_BLKIO_DEV:${S3LITE_BLKIO_RIOPS:-3000}} -e CARGO_INCREMENTAL -e CARGO_PROFILE_DEV_DEBUG -e CARGO_PROFILE_TEST_DEBUG -e GIT_CONFIG_COUNT -e GIT_CONFIG_KEY_0 -e GIT_CONFIG_VALUE_0 -v "$SRC:/work" -v "${S3LITE_TARGET_VOL:-${SILO_TARGET_VOL:-silo-target}}:/cargo-target" -v silo-cargo:/cargo-home \
  -e CARGO_TARGET_DIR="$TGT" -e CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-12}" "${S3LITE_DEV_IMAGE:-silo-dev}" "$@"
