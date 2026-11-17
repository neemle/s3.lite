#!/usr/bin/env bash
# Console REST differential test (DOS-83): starts the Go reference (.check/go_bin/silo-go) and the Rust binary on fresh
# volumes plus a Go replication target, runs scripts/console_diff.py against both consoles and removes everything it made.
#   SILO_TARGET_VOL=silo-target-console2 scripts/console_diff.sh [--only substr] [--show-all]
# Needs the images silo-dev / s3lite-oracle-py and the Rust binary in the target volume (scripts/dk.sh cargo build --bin s3lite).
set -uo pipefail
cd "$(dirname "$0")/.."
export MSYS_NO_PATHCONV=1
SRC="$PWD"; SEP=/
if command -v cygpath >/dev/null 2>&1; then SRC="$(cygpath -w "$PWD")"; SEP='\'; fi
p() { echo "${SRC}${SEP}${1//\//$SEP}"; }
P=s3lite-console-diff
NET=$P-net
TARGET_VOL="${SILO_TARGET_VOL:-silo-target-console2}"
cleanup() {
  docker rm -f $P-go $P-rust $P-tgt >/dev/null 2>&1
  docker volume rm -f $P-go $P-rust $P-tgt >/dev/null 2>&1
  docker network rm $NET >/dev/null 2>&1
}
trap cleanup EXIT
cleanup
docker network create $NET >/dev/null
for v in go rust tgt; do docker volume create $P-$v >/dev/null; done
GOENV=(-e MINIO_ROOT_USER=minioadmin -e MINIO_ROOT_PASSWORD=s3liteadmin123)
docker run -d --name $P-tgt --network $NET -v $P-tgt:/data -v "$(p .check/go_bin):/bin/gobin:ro" \
  -e MINIO_ROOT_USER=tgtadmin -e MINIO_ROOT_PASSWORD=tgtadmin123 alpine /bin/gobin/silo-go server /data >/dev/null
docker run -d --name $P-go --network $NET -v $P-go:/data -v "$(p .check/go_bin):/bin/gobin:ro" "${GOENV[@]}" \
  alpine /bin/gobin/silo-go server /data --console-address :9001 >/dev/null
docker run -d --name $P-rust --network $NET -v $P-rust:/data -v "$TARGET_VOL:/cargo-target:ro" -e RUST_BACKTRACE=1 "${GOENV[@]}" \
  -e S3LITE_SYS_DIR=.minio.sys -e S3LITE_INTERNAL_META_PREFIX=x-minio-internal- ${S3LITE_DEV_IMAGE:-silo-dev} /cargo-target/debug/s3lite server /data --console-address :9001 >/dev/null
docker run --rm --network $NET -v "$(p scripts):/py:ro" s3lite-oracle-py python - <<'PY'
import sys, time, requests
for host in ("s3lite-console-diff-go", "s3lite-console-diff-rust", "s3lite-console-diff-tgt"):
    for _ in range(120):
        try:
            ok = requests.get(f"http://{host}:9000/minio/health/ready", timeout=2).status_code == 200
            if ok and (host.endswith("tgt") or requests.get(f"http://{host}:9001/api/v1/login", timeout=2).status_code == 200):
                break
        except Exception:
            pass
        time.sleep(1)
    else:
        sys.exit("server not ready: " + host)
PY
[ $? = 0 ] || { docker logs $P-rust 2>&1 | tail -20; exit 2; }
docker run --rm --network $NET -v "$(p scripts):/py:ro" s3lite-oracle-py python /py/console_diff.py \
  http://$P-go:9001 http://$P-rust:9001 --tgt $P-tgt:9000 "$@"
RC=$?
docker run --rm --network $NET -v "$(p scripts):/py:ro" -v "$(p web/swagger.yml):/swagger.yml:ro" s3lite-oracle-py \
  python /py/console_coverage.py http://$P-rust:9001 /swagger.yml | grep -v '^ok ' 
[ "${PIPESTATUS[0]}" = 0 ] || RC=1
exit $RC
