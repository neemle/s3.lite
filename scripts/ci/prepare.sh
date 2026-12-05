#!/usr/bin/env bash
# CI: host directories that stand in for the dev container's docker volumes (scripts/dk.sh), so that actions/cache can keep
# them between runs and a self-hosted runner keeps them on its disk.
#   scripts/ci/prepare.sh <name>
# creates ~/.cache/s3lite-ci/cargo-home and ~/.cache/s3lite-ci/target-<name> (the path actions/cache saves in
# .github/actions/dev-env; S3LITE_CI_CACHE moves both, then the cache steps must follow) and exports for the later steps of the job
#   S3LITE_CARGO_VOL   the cargo home (registry, git checkouts, the RustSec advisory database)
#   S3LITE_TARGET_VOL  the cargo target directory of this job kind (check, test, release, ...)
#   GIT_CONFIG_*       safe.directory=* (the container is root, the checkout belongs to the runner user)
# Outside a workflow (no GITHUB_ENV) the assignments are printed.
set -euo pipefail
name="${1:?usage: prepare.sh <target-name>}"
base="${S3LITE_CI_CACHE:-$HOME/.cache/s3lite-ci}"
mkdir -p "$base/cargo-home" "$base/target-$name"
{
  echo "S3LITE_CARGO_VOL=$base/cargo-home"
  echo "S3LITE_TARGET_VOL=$base/target-$name"
  echo "GIT_CONFIG_COUNT=1"
  echo "GIT_CONFIG_KEY_0=safe.directory"
  echo "GIT_CONFIG_VALUE_0=*"
} >> "${GITHUB_ENV:-/dev/stdout}"
