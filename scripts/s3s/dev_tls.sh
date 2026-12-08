#!/usr/bin/env bash
# Quick loop for the s3s adapter over TLS (SSE-C needs it) on the build server, like scripts/s3s/dev.sh:
#   S3LITE_REMOTE_NAME=<n> scripts/s3s/dev_tls.sh up              fresh single-drive TLS server (self-signed certificate)
#   S3LITE_REMOTE_NAME=<n> scripts/s3s/dev_tls.sh aws [args...]   aws-cli against it (files of /tmp/<n>-files are /f)
#   S3LITE_REMOTE_NAME=<n> scripts/s3s/dev_tls.sh logs | down
set -euo pipefail
N="${S3LITE_REMOTE_NAME:?set S3LITE_REMOTE_NAME}"; R="${S3LITE_REMOTE:-rnr5090}"
exec ssh "$R" bash -s -- "$N" "$@" <<'REMOTE'
N="$1"; shift; P="$N-tdev"; H="$P-s1"; EP="https://$H:9000"
KEY="-e AWS_ACCESS_KEY_ID=smokeadmin -e AWS_SECRET_ACCESS_KEY=smokesecret123 -e AWS_DEFAULT_REGION=us-east-1 -e AWS_CA_BUNDLE=/certs/public.crt"
case "$1" in
up)
  docker rm -f "$H" >/dev/null 2>&1; docker network inspect "$P-net" >/dev/null 2>&1 || docker network create "$P-net" >/dev/null
  docker volume rm -f "$P-d1" "$P-c" >/dev/null 2>&1; docker volume create "$P-d1" >/dev/null; docker volume create "$P-c" >/dev/null
  docker run --rm -v "$P-c:/c" silo-dev sh -c "openssl req -x509 -newkey rsa:2048 -nodes -keyout /c/private.key -out /c/public.crt -days 2 -subj /CN=$H -addext subjectAltName=DNS:$H >/dev/null 2>&1"
  docker run -d --name "$H" --network "$P-net" -v "$P-d1:/data" -v "$P-c:/certs:ro" -v /dev/shm/s3lite-target:/cargo-target:ro -e RUST_BACKTRACE=1 \
    -e VENDOR_COMPAT=minio -e MINIO_KMS_SECRET_KEY=smoke-key:bXlzbW9rZWtleW15c21va2VrZXlteXNtb2tla2V5MTI= -e MINIO_ROOT_USER=smokeadmin \
    -e MINIO_ROOT_PASSWORD=smokesecret123 silo-dev "/cargo-target/$N/debug/s3lite" server /data --certs-dir /certs >/dev/null
  for i in $(seq 1 60); do docker logs "$H" 2>&1 | grep -q "^API:" && { echo up; exit 0; }; sleep 1; done
  echo "server not ready"; docker logs "$H" 2>&1 | tail -20; exit 1;;
aws) shift; mkdir -p "/tmp/$N-files"
  exec docker run --rm --network "$P-net" $KEY -e AWS_MAX_ATTEMPTS=1 -v "$P-c:/certs:ro" -v "/tmp/$N-files:/f" amazon/aws-cli --endpoint-url "$EP" "$@";;
logs) docker logs "$H" 2>&1 | tail -${2:-60};;
down) docker rm -f "$H" >/dev/null 2>&1; docker volume rm -f "$P-d1" "$P-c" >/dev/null 2>&1; docker network rm "$P-net" >/dev/null 2>&1; echo down;;
esac
REMOTE
