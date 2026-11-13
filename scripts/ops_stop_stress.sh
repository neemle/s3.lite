#!/usr/bin/env bash
# Repeated start/stop of the Rust server (DOS-83 shutdown panic): scripts/ops_stop_stress.sh <iterations> [SIGNAL] [data-tar]
# Counts clean exits, non-zero exits and 'panicked' lines. Logs: .check/ops_out/stress_<i>.log
cd "$(dirname "$0")/.."; export MSYS_NO_PATHCONV=1
N=${1:-10}; SIG=${2:-TERM}; TAR=${3:-}
SRC="$PWD"; command -v cygpath >/dev/null 2>&1 && SRC="$(cygpath -w "$PWD")"
NET=silo-ops-net; mkdir -p .check/ops_out; docker network inspect $NET >/dev/null 2>&1 || docker network create $NET >/dev/null
VOL=silo-ops-stress-vol; docker volume rm -f $VOL >/dev/null 2>&1; docker volume create $VOL >/dev/null
[ -n "$TAR" ] && docker run --rm -i -v $VOL:/data alpine tar -xf - -C /data < "$TAR"
bad=0
for i in $(seq $N); do
  docker rm -f silo-ops-stress >/dev/null 2>&1
  docker run -d --name silo-ops-stress --network $NET -v $VOL:/data -v silo-oracle-certs:/certs:ro -v ${SILO_TARGET_VOL:-silo-target-ops}:/cargo-target:ro \
    -e MINIO_ROOT_USER=oracleroot -e MINIO_ROOT_PASSWORD=oraclerootsecret -e MINIO_KMS_SECRET_KEY=oracle-key:MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY= -e MINIO_CI_CD=1 -e RUST_BACKTRACE=1 \
    silo-dev "${RUST_BIN:-/cargo-target/debug/silo}" server /data --address :9000 --console-address :9001 --certs-dir /certs >/dev/null
  for _ in $(seq 90); do docker logs silo-ops-stress 2>&1 | grep -q "^Docs:" && break; sleep 1; done
  sleep $((RANDOM % 4))
  docker kill -s "$SIG" silo-ops-stress >/dev/null
  timeout 150 docker wait silo-ops-stress >/dev/null
  code=$(docker inspect -f '{{.State.ExitCode}}' silo-ops-stress)
  docker logs silo-ops-stress > .check/ops_out/stress_$i.log 2>&1
  p=$(grep -c panicked .check/ops_out/stress_$i.log)
  echo "stop $i: exit=$code panics=$p"; [ "$code" != 0 ] && bad=$((bad+1)); [ "$p" != 0 ] && bad=$((bad+1))
done
docker rm -f silo-ops-stress >/dev/null 2>&1
echo "problems: $bad of $N"
