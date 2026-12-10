#!/usr/bin/env bash
# A throw-away server with the Angular console of frontend-classic/, on the shared build server (RAM disk only).
#
#   scripts/console_classic_dev.sh start     build the console (and the server if it is not built yet), ship the console, start the server
#   scripts/console_classic_dev.sh tunnel    forward the port to this machine (keeps running; stop it with ctrl-c)
#   scripts/console_classic_dev.sh stop      remove the container and the files on the server
#
# Console:  http://localhost:9000/_console/ through the tunnel, or http://<host of the server>:9000/_console/
# Sign in:  user admin, password adminadmin1234 (a test login of this throw-away server only).
# Nothing is written to the SSD of the server: the four drives are tmpfs mounts of the container, the console files and the
# server binary live under /dev/shm (the target of scripts/dkr.sh). Env: S3LITE_REMOTE (ssh alias, default rnr5090),
# S3LITE_REMOTE_NAME (name of the copy that dkr.sh builds, default the directory name), S3LITE_CONSOLE_PORT (default 9000),
# S3LITE_DEV_KMS_KEY (a static key "name:base64 of 32 bytes": the server gets a KMS, which bucket encryption needs).
set -euo pipefail
cd "$(dirname "$0")/.."
REMOTE="${S3LITE_REMOTE:-rnr5090}"
NAME="${S3LITE_REMOTE_NAME:-$(basename "$PWD")}"
PORT="${S3LITE_CONSOLE_PORT:-9000}"
CONTAINER=s3lite-console-classic
BASE=/dev/shm/s3lite-console-classic
BINARY="/dev/shm/s3lite-target/$NAME/debug/s3lite"
IMAGE="${S3LITE_DEV_IMAGE:-silo-dev}"
PASSWORD="${S3LITE_DEV_PASSWORD:-adminadmin1234}"
KMS_ENV=""
[ -n "${S3LITE_DEV_KMS_KEY:-}" ] && KMS_ENV="-e S3LITE_KMS_SECRET_KEY=$S3LITE_DEV_KMS_KEY"

case "${1:-start}" in
  stop)
    ssh "$REMOTE" "docker rm -f $CONTAINER >/dev/null 2>&1; rm -rf $BASE; echo stopped"
    ;;
  tunnel)
    echo "http://localhost:$PORT/_console/ (ctrl-c ends the tunnel)"
    exec ssh -N -L "$PORT:localhost:$PORT" "$REMOTE"
    ;;
  start)
    [ -f frontend-classic/dist/index.html ] || (cd frontend-classic && npx npm@11 ci --no-audit --no-fund && npm run build)
    ssh "$REMOTE" "test -x $BINARY" || scripts/dkr.sh scripts/dk.sh cargo build -p s3lite --bin s3lite
    tar -C frontend-classic/dist -cf - . | ssh "$REMOTE" "rm -rf $BASE/console && mkdir -p $BASE/console && tar -xf - -C $BASE/console"
    ssh "$REMOTE" "docker rm -f $CONTAINER >/dev/null 2>&1; docker run -d --name $CONTAINER -p $PORT:9000 \
      --tmpfs /data1:size=2g --tmpfs /data2:size=2g --tmpfs /data3:size=2g --tmpfs /data4:size=2g \
      -v $BINARY:/s3lite:ro -v $BASE/console:/console:ro \
      -e S3LITE_ROOT_USER=admin -e S3LITE_ROOT_PASSWORD=$PASSWORD $KMS_ENV \
      $IMAGE /s3lite server '/data{1...4}' --address :9000 --console-dir /console >/dev/null"
    for _ in $(seq 1 60); do
      code=$(ssh "$REMOTE" "curl -s -m 5 -o /dev/null -w '%{http_code}' http://localhost:$PORT/_console/" || true)
      [ "$code" = 200 ] && { echo "up: scripts/console_classic_dev.sh tunnel, then http://localhost:$PORT/_console/ (user admin)"; exit 0; }
      sleep 1
    done
    echo "the server did not come up: ssh $REMOTE docker logs $CONTAINER" >&2
    exit 1
    ;;
  *)
    echo "usage: $0 start|tunnel|stop" >&2
    exit 2
    ;;
esac
