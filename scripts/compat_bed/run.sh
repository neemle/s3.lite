#!/usr/bin/env bash
# Two-way on-disk compatibility bed (DOS-230): the original server and this server take turns on the SAME drives.
# Each turn reads what the other left, writes more, and hands the drives back; the answers a client sees, the bytes on the
# drives and the planted records of features nobody touches are compared. One container runs both server processes.
#
#   ORIGINAL_BIN=<path to an original server binary> scripts/compat_bed/run.sh
#
# Nothing is downloaded or built here. Environment:
#   ORIGINAL_BIN   server that defines the format (host path, Linux binary). BED_SELF=1 instead runs this server on both
#                  sides: a self-check of the bed that proves nothing about compatibility.
#   OURS_BIN       server under test (host path). Default: the debug binary in the cargo target volume,
#                  S3LITE_TARGET_VOL (silo-target) / S3LITE_TARGET_SUBDIR (bed) / debug / s3lite
#   ADMIN_CLIENT   host path of a client for the original admin API (the `mc` command line). Without it the original side
#                  gets no users, groups, policies, tiers, targets or stored configuration, and the report says so.
#   OURS_ADMIN     rest (default, /api/v1) or client (the same admin client as the original side)
#   OURS_ENV       extra environment of the server under test, "K=V K=V"; replaces the default compatibility profile
#   BED_IMAGE      python image with boto3, requests, cryptography, crc32c and glibc new enough for the binaries
#                  (default compat-bed-py: docker build -t compat-bed-py scripts/compat_bed, which downloads packages)
#   BED_LAYOUTS    "single erasure nokms" (default all)   BED_FIRST  "original ours" (default both: who writes first)
#   BED_OUT        report directory (default .check/compat_bed)
#   BED_REPAIR     1 (default): when the original cannot parse the stored configuration, report it, reset that subsystem
#                  with the admin client and restart, so the later checks still run; 0: leave the drives as found
set -euo pipefail
cd "$(dirname "$0")/../.."
export MSYS_NO_PATHCONV=1
host() { if command -v cygpath >/dev/null 2>&1; then cygpath -w "$1"; else printf '%s\n' "$1"; fi; }

OUT="${BED_OUT:-$PWD/.check/compat_bed}"; mkdir -p "$OUT"
IMAGE="${BED_IMAGE:-compat-bed-py}"
docker image inspect "$IMAGE" >/dev/null 2>&1 || { echo "image $IMAGE is missing (see the header of $0)" >&2; exit 2; }

mkdir -p "$OUT/drives"
MOUNTS=(-v "$(host "$OUT/drives"):/drives" -v "$(host "$PWD/scripts/compat_bed"):/bed:ro" -v "$(host "$PWD/tests/fixtures/vendor_compat.txt"):/profile.txt:ro" -v "$(host "$OUT"):/out")
ENVS=(-e "OURS_ADMIN=${OURS_ADMIN:-rest}" -e "BED_LAYOUTS=${BED_LAYOUTS:-single erasure nokms}" -e "BED_FIRST=${BED_FIRST:-original ours}")
ENVS+=(-e "BED_REPAIR=${BED_REPAIR:-1}")
[ -n "${OURS_ENV+x}" ] && ENVS+=(-e "OURS_ENV=$OURS_ENV")

if [ -n "${OURS_BIN:-}" ]; then
  MOUNTS+=(-v "$(host "$(cd "$(dirname "$OURS_BIN")" && pwd)"):/ours:ro"); ENVS+=(-e "OURS_BIN=/ours/$(basename "$OURS_BIN")")
else
  MOUNTS+=(-v "${S3LITE_TARGET_VOL:-silo-target}:/cargo-target:ro"); ENVS+=(-e "OURS_BIN=/cargo-target/${S3LITE_TARGET_SUBDIR:-bed}/debug/s3lite")
fi
if [ "${BED_SELF:-0}" = 1 ]; then
  ENVS+=(-e "BED_SELF=1")
else
  [ -f "${ORIGINAL_BIN:-}" ] || { echo "ORIGINAL_BIN must name an original server binary (or BED_SELF=1)" >&2; exit 2; }
  MOUNTS+=(-v "$(host "$(cd "$(dirname "$ORIGINAL_BIN")" && pwd)"):/original:ro"); ENVS+=(-e "ORIGINAL_BIN=/original/$(basename "$ORIGINAL_BIN")")
fi
if [ -n "${ADMIN_CLIENT:-}" ]; then
  MOUNTS+=(-v "$(host "$(cd "$(dirname "$ADMIN_CLIENT")" && pwd)"):/client:ro"); ENVS+=(-e "ADMIN_CLIENT=/client/$(basename "$ADMIN_CLIENT")")
fi

exec docker run --rm -i --name "${BED_NAME:-compat-bed}" --network none --ulimit nofile=65536:65536 \
  "${MOUNTS[@]}" "${ENVS[@]}" "$IMAGE" python -u /bed/bed.py "$@"
