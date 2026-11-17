#!/usr/bin/env bash
# Operational parity smoke (DOS-83): run the Go reference and the Rust binary with the same flags/env in Docker and
# capture banner, health/console responses and the exit code after a signal.
#   scripts/ops_smoke.sh case <go|rust> <label> [-e K=V]... [--tls] [--sni 'a.example.test b.example.test -'] [--signal TERM] [--volume V] -- <server args...>
#   CERTS_VOL=s3lite-ops-certs (default s3lite-oracle-certs) selects the certs directory mounted at /certs
# Results: .check/ops_out/<kind>_<label>.{log,probe.txt,exit}.   Compare with: diff .check/ops_out/go_X.probe.txt .check/ops_out/rust_X.probe.txt
# Needs the images silo-dev / s3lite-oracle-py, .check/go_bin/silo-go and the Rust binary in volume silo-target-ops
# (SILO_TARGET_VOL=silo-target-ops scripts/dk.sh cargo build --bin s3lite). RUST_BIN overrides the in-volume path.
set -uo pipefail
cd "$(dirname "$0")/.."
export MSYS_NO_PATHCONV=1
SRC="$PWD"; SEP=/
if command -v cygpath >/dev/null 2>&1; then SRC="$(cygpath -w "$PWD")"; SEP='\'; fi
p() { echo "${SRC}${SEP}${1//\//$SEP}"; }
NET=s3lite-ops-net
OUT=.check/ops_out; mkdir -p "$OUT"
docker network inspect $NET >/dev/null 2>&1 || docker network create $NET >/dev/null
RUST_BIN="${RUST_BIN:-/cargo-target/debug/s3lite}"
TARGET_VOL="${SILO_TARGET_VOL:-silo-target-ops}"
CERTS_VOL="${CERTS_VOL:-s3lite-oracle-certs}"

[ "${1:-}" = case ] || { sed -n 2,8p "$0"; exit 2; }
shift
KIND="$1" LABEL="$2"; shift 2
ENVS=() TLS=0 SIG=TERM VOL="" SNI=""
while [ $# -gt 0 ]; do
  case "$1" in
    -e) ENVS+=(-e "$2"); shift 2 ;;
    --tls) TLS=1; shift ;;
    --signal) SIG="$2"; shift 2 ;;
    --volume) VOL="$2"; shift 2 ;;
    --sni) SNI="$2"; TLS=1; shift 2 ;;   # space separated names ('-' = none): TLS handshake probe of API and console
    --) shift; break ;;
    *) echo "bad arg $1"; exit 2 ;;
  esac
done
NAME=s3lite-ops-$KIND-$LABEL
[ -n "$VOL" ] || { VOL=s3lite-ops-vol-$KIND-$LABEL; docker volume rm -f "$VOL" >/dev/null 2>&1; docker volume create "$VOL" >/dev/null; }
docker rm -f "$NAME" >/dev/null 2>&1
common=(-d --name "$NAME" --network $NET -v "$VOL:/data" -v "$CERTS_VOL:${CERTS_MOUNT:-/certs}:ro" "${ENVS[@]}")
if [ "$KIND" = go ]; then
  docker run "${common[@]}" -v "$(p .check/go_bin):/bin/gobin:ro" alpine /bin/gobin/silo-go "$@" >/dev/null
else
  docker run "${common[@]}" -e RUST_BACKTRACE=1 -e S3LITE_CONSOLE_DIR=/console -v "$(p web/ng/dist/s3lite-console/browser):/console:ro" -v "$TARGET_VOL:/cargo-target:ro" -e S3LITE_SYS_DIR=.minio.sys -e S3LITE_INTERNAL_META_PREFIX=x-minio-internal- ${S3LITE_DEV_IMAGE:-silo-dev} "$RUST_BIN" "$@" >/dev/null
fi
SCHEME=http; [ $TLS = 1 ] && SCHEME=https
CONSOLE=""
for a in "$@"; do case "$a" in --console-address=*) CONSOLE="${a#*=}" ;; esac; done
prev=""; for a in "$@"; do [ "$prev" = --console-address ] && CONSOLE="$a"; prev="$a"; done
PROBE_ARGS=("$SCHEME://$NAME:9000")
[ -n "$CONSOLE" ] && PROBE_ARGS+=(--console "$SCHEME://$NAME:${CONSOLE##*:}")
docker run --rm --network $NET -v "$(p scripts/ops):/py:ro" s3lite-oracle-py python /py/probe.py "${PROBE_ARGS[@]}" > "$OUT/${KIND}_${LABEL}.probe.txt" 2>&1
if [ -n "$SNI" ]; then
  : > "$OUT/${KIND}_${LABEL}.tls.txt"
  for port in 9000 ${CONSOLE:+${CONSOLE##*:}}; do
    echo "== port $port" >> "$OUT/${KIND}_${LABEL}.tls.txt"
    docker run --rm --network $NET -v "$(p scripts/ops):/py:ro" -v "$CERTS_VOL:/certs:ro" s3lite-oracle-py python /py/tls_probe.py "$NAME" "$port" /certs/CAs/ca.crt $SNI >> "$OUT/${KIND}_${LABEL}.tls.txt" 2>&1
  done
fi
docker kill -s "$SIG" "$NAME" >/dev/null
timeout 150 docker wait "$NAME" > "$OUT/${KIND}_${LABEL}.exit" 2>&1
docker logs "$NAME" > "$OUT/${KIND}_${LABEL}.log" 2>&1
echo "$KIND/$LABEL exit=$(cat "$OUT/${KIND}_${LABEL}.exit") panics=$(grep -c 'panicked' "$OUT/${KIND}_${LABEL}.log")"
docker rm "$NAME" >/dev/null
