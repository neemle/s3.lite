# Helper functions of the features suite (sourced by features_suite.sh and by ad-hoc debugging).
set -uo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
export MSYS_NO_PATHCONV=1
SRC="$PWD"
if command -v cygpath >/dev/null 2>&1; then SRC="$(cygpath -w "$PWD")"; SEP='\'; else SEP='/'; fi
p() { echo "${SRC}${SEP}${1//\//$SEP}"; }
NET=${NET:-s3lite-feat-net}
OUT=.check/feat_out; mkdir -p "$OUT"
TARGET_VOL="${SILO_TARGET_VOL:-silo-target-feat}"
RUST_BIN="${RUST_BIN:-/cargo-target/debug/s3lite}"
KMSKEY="feat-key:MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY="
AK=featroot SK=featrootsecret
SRV_ENV=()   # extra docker -e args for every server started by srv (set by a scenario)
docker network inspect $NET >/dev/null 2>&1 || docker network create $NET >/dev/null

py() { docker run --rm -i -e PYTHONPATH=/py --network $NET -v "$(p scripts/go_oracle):/py:ro" -v "$(p .check):/chk" -w /py s3lite-oracle-py python -X utf8 "$@"; }
fadm() { # fadm <server> <cmd> [args]   (feat-admin, madmin client)
  local s="$1"; shift
  docker run --rm --network $NET -e FEAT_TOKEN="${FEAT_TOKEN:-}" -v "$(p .check/go_bin):/b:ro" -v "$(p .check):/chk" -v "$(p scripts/go_oracle):/py:ro" alpine /b/feat-admin "http://$s:9000" "${FEAT_AK:-$AK}" "${FEAT_SK:-$SK}" "$@"; }

wait_ready() { # wait_ready <name> [timeout]
  local i; for ((i = 0; i < ${2:-120}; i++)); do
    [ "$(docker inspect -f '{{.State.Running}}' "$1" 2>/dev/null)" = true ] || { echo "server $1 not running"; docker logs --tail 30 "$1" 2>&1; return 1; }
    py - >/dev/null 2>&1 <<PYEOF
import requests, sys
try:
    sys.exit(0 if requests.get("http://$1:9000/minio/health/ready", timeout=2).status_code == 200 else 1)
except Exception:
    sys.exit(1)
PYEOF
    [ $? = 0 ] && return 0; sleep 1; done
  echo "server $1 not ready"; return 1; }

# srv <go|rust> <name> <vol> [docker args (-e K=V ...)] -- [server args]; single drive /data, plain HTTP, scanner fastest
srv() {
  local kind="$1" name="$2" vol="$3"; shift 3; local dargs=() sargs=()
  while [ $# -gt 0 ] && [ "$1" != -- ]; do dargs+=("$1"); shift; done; [ "${1:-}" = -- ] && shift; sargs=("$@")
  docker rm -f "$name" >/dev/null 2>&1
  local env=(-e MINIO_ROOT_USER=$AK -e MINIO_ROOT_PASSWORD=$SK -e MINIO_CI_CD=1 -e MINIO_SCANNER_SPEED=fastest
             -e MINIO_PROMETHEUS_AUTH_TYPE=public -e RUST_BACKTRACE=1)
  [ -n "${NO_STATIC_KMS:-}" ] || env+=(-e MINIO_KMS_SECRET_KEY="$KMSKEY")
  env+=("${SRV_ENV[@]}")
  if [ "$kind" = go ]; then
    docker run -d --name "$name" --network $NET --network-alias "$name" -v "$vol:/data" -v "$(p .check/go_bin):/bin/gobin:ro" "${env[@]}" "${dargs[@]}" \
      alpine /bin/gobin/silo-go server /data --address :9000 --console-address :9001 "${sargs[@]}" >/dev/null
  else
    docker run -d --name "$name" --network $NET -v "$vol:/data" -v "$TARGET_VOL:/cargo-target:ro" "${env[@]}" "${dargs[@]}" \
      -e S3LITE_SYS_DIR=.minio.sys -e S3LITE_INTERNAL_META_PREFIX=x-minio-internal- ${S3LITE_DEV_IMAGE:-silo-dev} "$RUST_BIN" server /data --address :9000 --console-address :9001 "${sargs[@]}" >/dev/null
  fi
  wait_ready "$name" "${BOOT_TIMEOUT:-120}"
}
stop() { # stop <name> <label>
  docker stop -t 60 "$1" >/dev/null 2>&1; mkdir -p "$OUT/logs"; docker logs "$1" > "$OUT/logs/$2.log" 2>&1
  echo "$2 exit=$(docker inspect -f '{{.State.ExitCode}}' "$1") panics=$(grep -c 'panicked' "$OUT/logs/$2.log")"; docker rm "$1" >/dev/null; }
load_tar() { docker volume rm -f "$2" >/dev/null 2>&1; docker volume create "$2" >/dev/null; docker run --rm -i -v "$2:/data" alpine tar -xf - -C /data < "$1"; }
export_vol() { docker run --rm -v "$1:/data:ro" alpine tar -C /data -cf - . > "$2"; }
newvol() { docker volume rm -f "$1" >/dev/null 2>&1; docker volume create "$1" >/dev/null; }
rmvols() { for v in "$@"; do docker volume rm -f "$v" >/dev/null 2>&1; done; }
diffrec() { # diffrec <feature> <a> <b>
  python3 scripts/go_oracle/feat_compare.py "$OUT/$1/$2.json" "$OUT/$1/$3.json" | tee "$OUT/$1/$2_vs_$3.diff.txt" | tail -${TAILN:-60}; }

