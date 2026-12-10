#!/usr/bin/env bash
# Hard-quota parity on a volume of the reference server (DOS-83): scripts/ops_quota.sh <ref|rust>   (needs .check/golden_go/single.tar)
cd "$(dirname "$0")/.."; export MSYS_NO_PATHCONV=1
SRC="$PWD"; command -v cygpath >/dev/null 2>&1 && SRC="$(cygpath -w "$PWD")"
KIND=$1; NET=s3lite-ops-net; VOL=s3lite-ops-q-$KIND; N=s3lite-ops-q$KIND
if [ "$KIND" = ref ]; then P=MINIO_; else P=S3LITE_; fi; H=${P%_}; H=${H,,}
docker network inspect $NET >/dev/null 2>&1 || docker network create $NET >/dev/null
docker volume rm -f $VOL >/dev/null 2>&1; docker volume create $VOL >/dev/null
docker run --rm -i -v $VOL:/data alpine tar -xf - -C /data < .check/golden_go/single.tar
docker rm -f $N >/dev/null 2>&1
E=(-e ${P}ROOT_USER=oracleroot -e ${P}ROOT_PASSWORD=oraclerootsecret -e ${P}KMS_SECRET_KEY=oracle-key:MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY= -e ${P}CI_CD=1)
if [ $KIND = ref ]; then
  docker run -d --name $N --network $NET -v $VOL:/data -v s3lite-oracle-certs:/certs:ro -v "$SRC/.check/go_bin:/bin/gobin:ro" "${E[@]}" alpine /bin/gobin/silo-go server /data --address :9000 --certs-dir /certs >/dev/null
else
  docker run -d --name $N --network $NET -v $VOL:/data -v s3lite-oracle-certs:/certs:ro -v ${SILO_TARGET_VOL:-silo-target-ops}:/cargo-target:ro -e RUST_BACKTRACE=1 "${E[@]}" -e VENDOR_COMPAT=minio -e S3LITE_INTERNAL_META_PREFIX=x-minio-internal- ${S3LITE_DEV_IMAGE:-silo-dev} "${RUST_BIN:-/cargo-target/debug/s3lite}" server /data --address :9000 --certs-dir /certs >/dev/null
fi
docker run --rm --network $NET -v "$SRC/scripts/ops:/py:ro" s3lite-oracle-py python -c "
import time,requests,urllib3;urllib3.disable_warnings()
for _ in range(120):
    try:
        if requests.get('https://$N:9000/$H/health/ready',verify=False,timeout=2).status_code==200: break
    except Exception: pass
    time.sleep(1)"
docker run --rm --network $NET -v "$SRC/scripts/ops:/py:ro" s3lite-oracle-py python /py/quota_probe.py https://$N:9000 oracleroot oraclerootsecret plain
echo "-- server log lines about usage/quota:"; docker logs $N 2>&1 | grep -i "unable to retrieve usage\|quota will not\|panicked" | head -3
docker stop -t 60 $N >/dev/null; echo "exit code $(docker inspect -f '{{.State.ExitCode}}' $N)"; docker rm $N >/dev/null
