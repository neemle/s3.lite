#!/usr/bin/env bash
# Two-way on-disk compatibility bed (DOS-230): the original server and this server take turns on the SAME drives.
# Each turn reads what the other left, writes more, and hands the drives back; the answers a client sees, the bytes on the
# drives and the planted records of features nobody touches are compared. One container of the official AWS CLI image
# runs both server processes and the turns (bed.sh); its S3 client is that CLI.
#
#   ORIGINAL_BIN=<original server> BED_READER=<static bed-reader> OURS_BIN=<server under test> scripts/compat_bed/run.sh
#
# Nothing is built here. Environment:
#   ORIGINAL_BIN   server that defines the format (host path, Linux binary). BED_SELF=1 instead runs this server on both
#                  sides: a self-check of the bed that proves nothing about compatibility.
#   OURS_BIN       server under test (host path)
#   BED_READER     tools/bed-reader built for the image, statically linked (host path)
#   ADMIN_CLIENT   host path of a client for the original admin API (the `mc` command line). Without it the original side
#                  gets no users, groups, policies, tiers, targets or stored configuration, and the report says so.
#   OURS_ADMIN     rest (default, /api/v1) or client (the same admin client as the original side)
#   OURS_ENV       extra environment of the server under test, "K=V K=V"; replaces the default compatibility profile
#   BED_IMAGE      amazon/aws-cli:latest (default), pulled on every run: the newest client is what is tested, and the
#                  digest and the version of the run are printed
#   BED_LAYOUTS    "single erasure nokms" (default all)   BED_FIRST  "original ours" (default both: who writes first)
#   BED_OUT        report directory (default .check/compat_bed)
#   BED_REPAIR     1 (default): when the original cannot parse the stored configuration, report it, reset that subsystem
#                  with the admin client and restart, so the later checks still run; 0: leave the drives as found
set -euo pipefail
shopt -s inherit_errexit
cd "$(dirname "$0")/../.."
export MSYS_NO_PATHCONV=1
host() { if command -v cygpath >/dev/null 2>&1; then cygpath -w "$1"; else printf '%s\n' "$1"; fi; }
die() { echo "$1" >&2; exit 2; }
directory() { (cd "$(dirname "$1")" && pwd); }

OUT="${BED_OUT:-$PWD/.check/compat_bed}"; mkdir -p "$OUT"
IMAGE="${BED_IMAGE:-amazon/aws-cli:latest}"
[ -f "${OURS_BIN:-}" ] || die "OURS_BIN must name the server under test"
[ -f "${BED_READER:-}" ] || die "BED_READER must name the built tools/bed-reader"

docker pull --quiet "$IMAGE" >/dev/null
digest=$(docker image inspect --format '{{index .RepoDigests 0}}' "$IMAGE")
version=$(docker run --rm --network none "$IMAGE" --version)
echo "client image: $digest"
echo "client: $version"

# one self-signed end-entity certificate for 127.0.0.1, trusted by every server (replication and tier targets); a
# CA:TRUE leaf is refused by rustls
CERTS=$(mktemp -d)
trap 'rm -f "$CERTS"/CAs/* "$CERTS"/public.crt "$CERTS"/private.key; rmdir "$CERTS"/CAs "$CERTS"' EXIT
mkdir "$CERTS/CAs"
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -keyout "$CERTS/private.key" \
  -out "$CERTS/public.crt" -days 30 -subj /CN=bed -addext 'subjectAltName=IP:127.0.0.1,DNS:localhost' \
  -addext 'basicConstraints=critical,CA:FALSE' 2>/dev/null
cp "$CERTS/public.crt" "$CERTS/CAs/bed.crt"

MOUNTS=(-v "$(host "$PWD/scripts/compat_bed"):/bed:ro" -v "$(host "$PWD/tests/fixtures/vendor_compat.txt"):/profile.txt:ro"
  -v "$(host "$OUT"):/out" -v "$(host "$CERTS"):/certs:ro"
  -v "$(host "$(directory "$OURS_BIN")"):/ours:ro" -v "$(host "$(directory "$BED_READER")"):/reader:ro")
ENVS=(-e "OURS_BIN=/ours/$(basename "$OURS_BIN")" -e "BED_READER=/reader/$(basename "$BED_READER")")
ENVS+=(-e "OURS_ADMIN=${OURS_ADMIN:-rest}" -e "BED_LAYOUTS=${BED_LAYOUTS:-single erasure nokms}")
ENVS+=(-e "BED_FIRST=${BED_FIRST:-original ours}" -e "BED_REPAIR=${BED_REPAIR:-1}")
[ -n "${OURS_ENV+x}" ] && ENVS+=(-e "OURS_ENV=$OURS_ENV")
if [ "${BED_SELF:-0}" = 1 ]; then
  ENVS+=(-e "BED_SELF=1")
else
  [ -f "${ORIGINAL_BIN:-}" ] || die "ORIGINAL_BIN must name an original server binary (or BED_SELF=1)"
  MOUNTS+=(-v "$(host "$(directory "$ORIGINAL_BIN")"):/original:ro"); ENVS+=(-e "ORIGINAL_BIN=/original/$(basename "$ORIGINAL_BIN")")
fi
if [ -n "${ADMIN_CLIENT:-}" ]; then
  MOUNTS+=(-v "$(host "$(directory "$ADMIN_CLIENT")"):/client:ro"); ENVS+=(-e "ADMIN_CLIENT=/client/$(basename "$ADMIN_CLIENT")")
fi

# the image holds only what it holds: a missing tool has to fail here, by name, not as an empty answer in the middle
TOOLS="aws jq curl awk sed find sort tail head wc sha256sum md5sum base64 od tr cut mktemp date iconv xargs timeout cp cat"
docker run --rm -i --name "${BED_NAME:-compat-bed}" --network none --ulimit nofile=65536:65536 \
  "${MOUNTS[@]}" "${ENVS[@]}" --entrypoint bash "$IMAGE" -c '
    set -e
    for tool in '"$TOOLS"'; do command -v "$tool" >/dev/null || { echo "the image has no $tool" >&2; exit 2; }; done
    mkdir -p /tmp/bed-certs && cp -r /certs/. /tmp/bed-certs/
    exec bash /bed/bed.sh "$@"' bed "$@"
