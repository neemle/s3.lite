#!/usr/bin/env bash
# sd_notify parity (DOS-83): scripts/ops_sdnotify.sh <ref|rust> [signal]  -- prints the READY/STOPPING datagrams the server sends to $NOTIFY_SOCKET.
cd "$(dirname "$0")/.."; export MSYS_NO_PATHCONV=1
SRC="$PWD"; command -v cygpath >/dev/null 2>&1 && SRC="$(cygpath -w "$PWD")"
KIND=$1; SIG=${2:-TERM}; NET=s3lite-ops-net; L=s3lite-ops-notify-$KIND
if [ "$KIND" = ref ]; then P=MINIO_; else P=S3LITE_; fi; H=${P%_}; H=${H,,}
docker network inspect $NET >/dev/null 2>&1 || docker network create $NET >/dev/null
docker rm -f $L s3lite-ops-sdn-$KIND >/dev/null 2>&1; docker volume rm -f s3lite-ops-notify-vol >/dev/null 2>&1; docker volume create s3lite-ops-notify-vol >/dev/null
docker run -d --name $L -v s3lite-ops-notify-vol:/n -v "$SRC/scripts/ops:/py:ro" s3lite-oracle-py python -u /py/notify_listener.py /n/sock >/dev/null
sleep 2
C=(-d --name s3lite-ops-sdn-$KIND --network $NET -v s3lite-ops-notify-vol:/n -e NOTIFY_SOCKET=/n/sock -e ${P}ROOT_USER=opsroot -e ${P}ROOT_PASSWORD=opsrootsecret)
if [ $KIND = ref ]; then docker run "${C[@]}" -v "$SRC/.check/go_bin:/bin/gobin:ro" alpine /bin/gobin/silo-go server /data >/dev/null
else docker run "${C[@]}" -v ${SILO_TARGET_VOL:-silo-target-ops}:/cargo-target:ro -e VENDOR_COMPAT=minio -e S3LITE_INTERNAL_META_PREFIX=x-minio-internal- ${S3LITE_DEV_IMAGE:-silo-dev} "${RUST_BIN:-/cargo-target/debug/s3lite}" server /data >/dev/null; fi
for i in $(seq 120); do
  docker logs s3lite-ops-sdn-$KIND 2>&1 | grep -q "^Docs:" && break; sleep 1; done
sleep 3; docker kill -s $SIG s3lite-ops-sdn-$KIND >/dev/null; docker wait s3lite-ops-sdn-$KIND >/dev/null; sleep 1
echo "$KIND notify datagrams:"; docker logs $L 2>&1 | grep -v listening
docker rm -f $L s3lite-ops-sdn-$KIND >/dev/null
