#!/usr/bin/env bash
# A throw-away server with the web console, to look at the console in a browser.
#
#   scripts/console_dev.sh            build the console and the server if needed, start the server
#   scripts/console_dev.sh stop       stop it and drop its drives
#
# Console:  http://localhost:9000/_console/
# Sign in:  user admin, password adminadmin1234 (a test login of this local server only; the data lives in docker volumes).
# The server serves frontend/dist from a bind mount, so `cd frontend && npm run watch` shows a change after a reload.
set -euo pipefail
cd "$(dirname "$0")/.."
export MSYS_NO_PATHCONV=1
NAME=s3lite-console
TARGET_VOL="${S3LITE_TARGET_VOL:-${SILO_TARGET_VOL:-silo-target}}"
IMAGE="${S3LITE_DEV_IMAGE:-silo-dev}"
SRC="$PWD"; if command -v cygpath >/dev/null 2>&1; then SRC="$(cygpath -w "$PWD")"; fi

if [ "${1:-}" = stop ]; then
  docker rm -f "$NAME" >/dev/null 2>&1 || true
  for i in 1 2 3 4; do docker volume rm -f "$NAME-d$i" >/dev/null 2>&1 || true; done
  echo "stopped"
  exit 0
fi

[ -f frontend/dist/index.html ] || (cd frontend && npm install --no-audit --no-fund && npm run build)
scripts/dk.sh cargo build -p s3lite --bin s3lite

docker rm -f "$NAME" >/dev/null 2>&1 || true
for i in 1 2 3 4; do docker volume create "$NAME-d$i" >/dev/null; done
docker run -d --name "$NAME" -p 9000:9000 \
  -v "$TARGET_VOL:/cargo-target:ro" -v "$SRC/frontend/dist:/console:ro" \
  -v "$NAME-d1:/data1" -v "$NAME-d2:/data2" -v "$NAME-d3:/data3" -v "$NAME-d4:/data4" \
  -e S3LITE_ROOT_USER=admin -e S3LITE_ROOT_PASSWORD=adminadmin1234 \
  "$IMAGE" /cargo-target/debug/s3lite server '/data{1...4}' --address :9000 --console-dir /console >/dev/null

for _ in $(seq 1 60); do
  code=$(curl -s -m 5 -o /dev/null -w '%{http_code}' http://localhost:9000/_console/ || true)
  [ "$code" = 200 ] && { echo "console: http://localhost:9000/_console/  (user admin, password in this script)"; exit 0; }
  sleep 1
done
echo "the server did not come up; docker logs $NAME" >&2
exit 1
