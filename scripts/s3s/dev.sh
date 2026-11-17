#!/usr/bin/env bash
# Quick loop for the s3s adapter on the build server (no smoke harness): a dev server of the binary built by
#   S3LITE_REMOTE_NAME=<n> scripts/dkr.sh scripts/dk.sh cargo build --bin s3lite
# and the smoke clients pointed at it. Containers are named <n>-dev-*, the clients and scripts come from the synced tree.
#   S3LITE_REMOTE_NAME=<n> scripts/s3s/dev.sh up              (re)start a fresh single-drive server with S3LITE_S3S=on
#   S3LITE_REMOTE_NAME=<n> scripts/s3s/dev.sh aws [args...]   aws-cli against it (e.g. s3api put-object ... --debug); files in /f
#   S3LITE_REMOTE_NAME=<n> scripts/s3s/dev.sh cases aws|boto|chunked|auth|lists   the smoke case scripts against it (auth: no S3LITE_DOMAIN, so no virtual-host cases)
#   S3LITE_REMOTE_NAME=<n> scripts/s3s/dev.sh logs | down
# `aws` mounts /tmp/<n>-files of the server as /f. Run the sync first (any scripts/dkr.sh call) so the case scripts are current.
set -euo pipefail
N="${S3LITE_REMOTE_NAME:?set S3LITE_REMOTE_NAME}"; R="${S3LITE_REMOTE:-rnr5090}"
exec ssh "$R" bash -s -- "$N" "$@" <<'REMOTE'
N="$1"; shift; P="$N-dev"; S="/dev/shm/s3lite/$N/src/scripts/smoke"; EP="http://$P-s1:9000"
KEY="-e AWS_ACCESS_KEY_ID=smokeadmin -e AWS_SECRET_ACCESS_KEY=smokesecret123 -e AWS_DEFAULT_REGION=us-east-1"
case "$1" in
up)
  docker rm -f "$P-s1" >/dev/null 2>&1; docker network inspect "$P-net" >/dev/null 2>&1 || docker network create "$P-net" >/dev/null
  docker volume rm -f "$P-d1" >/dev/null 2>&1; docker volume create "$P-d1" >/dev/null
  docker run -d --name "$P-s1" --network "$P-net" -v "$P-d1:/data" -v /dev/shm/s3lite-target:/cargo-target:ro -e RUST_BACKTRACE=1 \
    -e S3LITE_S3S=on -e MINIO_KMS_SECRET_KEY=smoke-key:bXlzbW9rZWtleW15c21va2VrZXlteXNtb2tla2V5MTI= -e MINIO_ROOT_USER=smokeadmin \
    -e MINIO_ROOT_PASSWORD=smokesecret123 silo-dev "/cargo-target/$N/debug/s3lite" server /data >/dev/null
  for i in $(seq 1 90); do docker run --rm --network "$P-net" alpine wget -q -O /dev/null "$EP/minio/health/ready" 2>/dev/null && { echo up; exit 0; }; sleep 1; done
  echo "server not ready"; docker logs "$P-s1" 2>&1 | tail -20; exit 1;;
aws) shift; mkdir -p "/tmp/$N-files"
  exec docker run --rm --network "$P-net" $KEY -e AWS_MAX_ATTEMPTS=1 -v "/tmp/$N-files:/f" amazon/aws-cli --endpoint-url "$EP" "$@";;
cases)
  case "$2" in
  aws) exec docker run --rm --network "$P-net" --entrypoint bash -v "$S:/smoke:ro" $KEY -e EP="$EP" -e SSE=1 amazon/aws-cli /smoke/aws_cases.sh;;
  boto|chunked|auth|lists)
    docker image inspect "$N-py" >/dev/null 2>&1 || printf 'FROM python:3.12-slim\nRUN pip install -q --no-cache-dir boto3 requests crc32c paramiko pyjwt cryptography\n' | docker build -q -t "$N-py" - >/dev/null
    f=boto_cases.py; [ "$2" = chunked ] && f=chunked_cases.py; [ "$2" = auth ] && f=auth_cases.py; [ "$2" = lists ] && f=list_bucket_cases.py
    exec docker run --rm --network "$P-net" -v "$S:/smoke:ro" -e EP="$EP" -e AK=smokeadmin -e SK=smokesecret123 "$N-py" python -u "/smoke/$f";;
  esac;;
logs) docker logs "$P-s1" 2>&1 | tail -${2:-60};;
down) docker rm -f "$P-s1" >/dev/null 2>&1; docker volume rm -f "$P-d1" >/dev/null 2>&1; docker network rm "$P-net" >/dev/null 2>&1; echo down;;
esac
REMOTE
