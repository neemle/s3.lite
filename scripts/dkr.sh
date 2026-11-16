#!/usr/bin/env bash
# Run a command on the shared build server in a synced copy of this tree (builds there, not in the local Docker).
#   scripts/dkr.sh scripts/dk.sh cargo check --workspace --all-targets
#   scripts/dkr.sh scripts/smoke/run.sh single        (smoke runs on the server too; one run.sh at a time per prefix)
#   scripts/dkr.sh --clean                            (remove this tree's copy and its cargo target on the server)
# Env: S3LITE_REMOTE (ssh alias, default rnr5090), S3LITE_REMOTE_NAME (copy name, default = directory name),
# S3LITE_TARGET_SUBDIR / SMOKE_PREFIX / CARGO_BUILD_JOBS (default 16) are forwarded. The server build uses
# CARGO_PROFILE_*_DEBUG=0 and CARGO_INCREMENTAL=0 (4 GB target instead of 25+ GB). The tree (incl. .git, excl. target)
# is re-sent on every call, so uncommitted edits are built as they are.
set -euo pipefail
cd "$(dirname "$0")/.."
R="${S3LITE_REMOTE:-rnr5090}"; N="${S3LITE_REMOTE_NAME:-$(basename "$PWD")}"; B="s3lite-work/agents/$N"
if [ "${1:-}" = "--clean" ]; then
  ssh "$R" "docker run --rm -v \$HOME/s3lite-work/agents:/a -v silo-target-final:/t alpine rm -rf /a/$N /t/$N; echo cleaned $N"; exit 0
fi
tar --exclude=./target --exclude=./.check -cf - . | ssh "$R" "mkdir -p $B && docker run --rm -v \$HOME/$B:/b alpine rm -rf /b/src && mkdir -p $B/src && tar -xf - -C $B/src"
FWD=""; for v in S3LITE_TARGET_SUBDIR SMOKE_PREFIX SMOKE_RELEASE S3LITE_TARGET_VOL; do [ -n "${!v:-}" ] && FWD="$FWD $v=$(printf %q "${!v}")"; done
[ -z "${S3LITE_TARGET_SUBDIR:-}" ] && FWD="$FWD S3LITE_TARGET_SUBDIR=$N"
CMD=$(printf '%q ' "$@")
exec ssh "$R" "cd \$HOME/$B/src && env CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-16} CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=safe.directory 'GIT_CONFIG_VALUE_0=*'$FWD $CMD"
