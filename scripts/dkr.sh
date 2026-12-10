#!/usr/bin/env bash
# Run a command on the shared build server in a synced copy of this tree (builds there, not in the local Docker).
#   scripts/dkr.sh scripts/dk.sh cargo check --workspace --all-targets
#   scripts/dkr.sh scripts/smoke/run.sh single        (smoke runs on the server too; one run.sh at a time per prefix)
#   scripts/dkr.sh --clean                            (remove this tree's copy and its cargo target on the server)
# Env: S3LITE_REMOTE (ssh alias, default rnr5090), S3LITE_REMOTE_NAME (copy name, default = directory name),
# S3LITE_TARGET_SUBDIR / SMOKE_PREFIX / CARGO_BUILD_JOBS (default 16) are forwarded. The server build uses
# CARGO_PROFILE_*_DEBUG=0 and CARGO_INCREMENTAL=0 (4 GB target instead of 25+ GB). The tree (tracked + untracked non-ignored files and .git, so no node_modules or target)
# is re-sent on every call, so uncommitted edits are built as they are.
# RAM instead of SSD (the server's DRAM-less NVMe hangs under sustained writes): the tree lives in /dev/shm/s3lite/<name> and the
# cargo target in the host directory /dev/shm/s3lite-target (bind-mounted as the target volume; a docker tmpfs *volume* would lose
# its content whenever the last container stops). Both vanish on a reboot and are rebuilt on the next call.
# S3LITE_TARGET_VOL=silo-target-final goes back to the SSD volume. Registry downloads stay on the SSD.
# At most S3LITE_REMOTE_SLOTS (default 5) runs are active at once on the server; the rest wait for a slot.
set -euo pipefail
cd "$(dirname "$0")/.."
R="${S3LITE_REMOTE:-rnr5090}"; N="${S3LITE_REMOTE_NAME:-$(basename "$PWD")}"; D="/dev/shm/s3lite/$N"; RAMT="/dev/shm/s3lite-target"
if [ "${1:-}" = "--clean" ]; then
  ssh "$R" "docker run --rm -v /dev/shm:/s -v \$HOME/s3lite-work/agents:/a alpine rm -rf /s/s3lite/$N /s/s3lite-target/$N /a/$N; docker volume inspect silo-target-final >/dev/null 2>&1 && docker run --rm -v silo-target-final:/t alpine rm -rf /t/$N; echo cleaned $N"; exit 0
fi
{ git ls-files -z --cached --others --exclude-standard; printf '.git\0'; } | tar --null --ignore-failed-read -T - -cf - 2>/dev/null | ssh "$R" "mkdir -p /dev/shm/s3lite $RAMT /dev/shm/s3lite-smoke && docker run --rm -v /dev/shm/s3lite:/s alpine rm -rf /s/$N/src && mkdir -p $D/src && tar -xf - -C $D/src"
[ -z "${S3LITE_TARGET_VOL:-}" ] && export S3LITE_TARGET_VOL="$RAMT"
export S3LITE_TMPFS_SIZE="${S3LITE_TMPFS_SIZE:-16g}"
# The server's NVMe has no DRAM and few IOPS: smoke data goes to RAM and docker caps what a build may write to the disk.
export S3LITE_SMOKE_RAM_DIR="${S3LITE_SMOKE_RAM_DIR:-/dev/shm/s3lite-smoke}" S3LITE_BLKIO_DEV="${S3LITE_BLKIO_DEV:-/dev/nvme0n1}"
FWD=""; for v in S3LITE_SMOKE_RAM_DIR S3LITE_BLKIO_DEV S3LITE_TMPFS_SIZE S3LITE_TARGET_SUBDIR SMOKE_PREFIX SMOKE_RELEASE S3LITE_TARGET_VOL S3LITE_DEV_IMAGE; do [ -n "${!v:-}" ] && FWD="$FWD $v=$(printf %q "${!v}")"; done
[ -z "${S3LITE_TARGET_SUBDIR:-}" ] && FWD="$FWD S3LITE_TARGET_SUBDIR=$N"
CMD=$(printf '%q ' "$@")
RUN="cd $D/src && env CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-16} CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=safe.directory 'GIT_CONFIG_VALUE_0=*'$FWD $CMD"
SLOTS="${S3LITE_REMOTE_SLOTS:-5}"
exec ssh "$R" "mkdir -p \$HOME/s3lite-work/slots; while :; do for i in \$(seq 0 $((SLOTS-1))); do exec 9>\$HOME/s3lite-work/slots/\$i; if flock -n 9; then $RUN; exit \$?; fi; done; sleep 5; done"
