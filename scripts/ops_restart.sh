#!/usr/bin/env bash
# Admin API `service restart` / `service stop` parity (DOS-83): scripts/ops_restart.sh <ref|rust>
# restart: POST /api/v1/service/restart must answer, the server re-exec in place (same container, pid 1) and become
# ready again; stop: POST ...action=stop must end the process with exit code 0.
cd "$(dirname "$0")/.."; export MSYS_NO_PATHCONV=1
SRC="$PWD"; command -v cygpath >/dev/null 2>&1 && SRC="$(cygpath -w "$PWD")"
KIND=$1; NET=s3lite-ops-net; N=s3lite-ops-rs-$KIND
if [ "$KIND" = ref ]; then P=MINIO_; else P=S3LITE_; fi; H=${P%_}; H=${H,,}
docker network inspect $NET >/dev/null 2>&1 || docker network create $NET >/dev/null
docker rm -f $N >/dev/null 2>&1; docker volume rm -f $N-vol >/dev/null 2>&1; docker volume create $N-vol >/dev/null
C=(-d --name $N --network $NET -v $N-vol:/data -e ${P}ROOT_USER=opsroot -e ${P}ROOT_PASSWORD=opsrootsecret)
if [ $KIND = ref ]; then docker run "${C[@]}" -v "$SRC/.check/go_bin:/bin/gobin:ro" alpine /bin/gobin/silo-go server /data >/dev/null
else docker run "${C[@]}" -v ${SILO_TARGET_VOL:-silo-target-ops}:/cargo-target:ro -e VENDOR_COMPAT=minio -e S3LITE_INTERNAL_META_PREFIX=x-minio-internal- ${S3LITE_DEV_IMAGE:-silo-dev} "${RUST_BIN:-/cargo-target/debug/s3lite}" server /data >/dev/null; fi
call() { docker run --rm --network $NET -e HEALTH_PREFIX=/$H -v "$SRC/scripts/ops:/py:ro" s3lite-oracle-py python /py/admin_call.py http://$N:9000 opsroot opsrootsecret "$@"; }
for i in $(seq 120); do docker logs $N 2>&1 | grep -q "^Docs:" && break; sleep 1; done
sleep 2
echo "--- restart"; call POST "/api/v1/service/restart" --wait-ready
echo "container running after restart: $(docker inspect -f '{{.State.Running}} restarts={{.RestartCount}}' $N)"
docker run --rm --network $NET -e HEALTH_PREFIX=/$H -v "$SRC/scripts/ops:/py:ro" s3lite-oracle-py python /py/probe.py http://$N:9000 2>&1 | grep -c "^GET /$H/health/live -> 200" | sed 's/^/health live 200 after restart: /'
echo "--- stop"; call POST "/api/v1/service/stop"
timeout 150 docker wait $N >/dev/null; echo "exit code after service stop: $(docker inspect -f '{{.State.ExitCode}}' $N)"
docker logs $N 2>&1 | grep -i "restart\|stopping\|signal\|panicked\|Exiting" | sed 's/^/  log: /'
docker rm $N >/dev/null
