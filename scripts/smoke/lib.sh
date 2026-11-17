# Shared helpers of the live smoke suite (sourced by run.sh). Containers/network/volumes are named ${SMOKE_PREFIX}-*.
# The server binary comes from the cargo target volume (scripts/dk.sh with S3LITE_TARGET_SUBDIR), the clients are
# amazon/aws-cli (aws-chunked default) and python:3.12-slim + boto3 (image ${SMOKE_PREFIX}-py).
export MSYS_NO_PATHCONV=1
SMOKE_PREFIX="${SMOKE_PREFIX:-s3lite-smoke}"
SMOKE_NET="$SMOKE_PREFIX-net"
SMOKE_TARGET_VOL="${S3LITE_TARGET_VOL:-silo-target-final}"
SMOKE_SUBDIR="${S3LITE_TARGET_SUBDIR:-smoke}"
SMOKE_BIN="${SMOKE_BIN:-/cargo-target/$SMOKE_SUBDIR/debug/s3lite}"
# SMOKE_GO: directory holding the Go reference server binary `minio` (only the interop and mixed scenarios, SKIP without it). Admin
# calls of the scenarios are curl --aws-sigv4 REST calls (admin.sh), no mc client is used.
SMOKE_USER=smokeadmin
SMOKE_PASS=smokesecret123
SMOKE_OUT="${SMOKE_OUT:-$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)/.check/smoke_out}"
SMOKE_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SMOKE_DIR_WIN="$SMOKE_DIR"; command -v cygpath >/dev/null 2>&1 && SMOKE_DIR_WIN="$(cygpath -w "$SMOKE_DIR")"
# S3LITE_SMOKE_RAM_DIR=<host dir in RAM, e.g. /dev/shm/s3lite-smoke>: every `docker volume create NAME` of the suite becomes a
# bind-type local volume on that directory, so the data of the smoke servers never touches the disk (and survives container restarts).
if [ -n "${S3LITE_SMOKE_RAM_DIR:-}" ]; then
  docker() {
    if [ "${1:-}" = volume ] && [ "${2:-}" = create ] && [ -n "${3:-}" ] && [ "${3#-}" = "$3" ]; then
      mkdir -p "$S3LITE_SMOKE_RAM_DIR/$3" && command docker volume create --driver local --opt type=none --opt o=bind         --opt device="$S3LITE_SMOKE_RAM_DIR/$3" "$3"
    else command docker "$@"; fi
  }
fi
mkdir -p "$SMOKE_OUT"

sm_net() { docker network inspect "$SMOKE_NET" >/dev/null 2>&1 || docker network create "$SMOKE_NET" >/dev/null; }

# sm_server NAME [-v vol:/path]... -- server-args...   (extra env via SM_ENV array)
sm_server() {
  local name="$SMOKE_PREFIX-$1"; shift
  local vols=()
  while [ "$1" != "--" ]; do vols+=("$1" "$2"); shift 2; done; shift
  docker rm -f "$name" >/dev/null 2>&1
  docker run -d --name "$name" --network "$SMOKE_NET" "${vols[@]}" \
    -v "$SMOKE_TARGET_VOL:/cargo-target:ro" -e RUST_BACKTRACE=1 -e MINIO_ROOT_USER=$SMOKE_USER -e MINIO_ROOT_PASSWORD=$SMOKE_PASS -e S3LITE_S3S="${S3LITE_S3S:-on}" \
    "${SM_ENV[@]}" ${S3LITE_DEV_IMAGE:-silo-dev} "$SMOKE_BIN" "$@" >/dev/null
}

sm_wait_ready() { # name [seconds]
  local host="$SMOKE_PREFIX-$1" i
  for i in $(seq 1 "${2:-120}"); do
    # ready answers 200 even before the object layer exists (it only sets x-minio-server-status: unavailable, as upstream does)
    docker run --rm --network "$SMOKE_NET" alpine sh -c "wget -q -S -O /dev/null http://$host:9000/minio/health/ready 2>&1 | grep -qi 'HTTP/1.1 200' && ! wget -q -S -O /dev/null http://$host:9000/minio/health/ready 2>&1 | grep -qi 'x-minio-server-status: unavailable'" 2>/dev/null && return 0
    [ "$(docker inspect -f '{{.State.Running}}' "$host" 2>/dev/null)" = true ] || { echo "server $host died"; return 1; }
    sleep 1
  done
  echo "server $host not ready"; return 1
}

# After /minio/health/ready: wait until an authenticated request is served (a distributed node answers ServerNotInitialized
# for a while after ready, as upstream does) and print how long that took.
sm_wait_api() { # name
  docker run --rm --network "$SMOKE_NET" --entrypoint bash -e AWS_ACCESS_KEY_ID=$SMOKE_USER -e AWS_SECRET_ACCESS_KEY=$SMOKE_PASS     -e AWS_DEFAULT_REGION=us-east-1 -e AWS_MAX_ATTEMPTS=1 amazon/aws-cli -c     "for i in \$(seq 1 120); do aws --endpoint-url http://$SMOKE_PREFIX-$1:9000 s3api list-buckets >/dev/null 2>&1 && { echo \"API of $1 served after \$i s of polling\"; exit 0; }; sleep 1; done; echo \"API of $1 never served\"; exit 1"
}

sm_logs() { docker logs "$SMOKE_PREFIX-$1" > "$SMOKE_OUT/$2.log" 2>&1; }

# scan a server log for panics and unusual errors; prints a one line verdict, returns 1 when a panic is present
sm_scan() { # logfile
  local f="$1" p
  p=$(grep -ciE "panicked|thread '.*' panic|RUST_BACKTRACE|called .Option::unwrap|called .Result::unwrap|stack overflow|SIGSEGV" "$f")
  echo "SCAN $(basename "$f"): panics=$p lines=$(wc -l < "$f") errors=$(grep -ciE 'error|fail' "$f")"
  [ "$p" = 0 ]
}

sm_aws() { # run a bash script file inside the aws-cli image: sm_aws script.sh endpoint [env...]
  local script="$1" ep="$2"; shift 2
  docker run --rm --network "$SMOKE_NET" --entrypoint bash -v "$SMOKE_DIR_WIN:/smoke:ro" \
    -e AWS_ACCESS_KEY_ID=$SMOKE_USER -e AWS_SECRET_ACCESS_KEY=$SMOKE_PASS -e AWS_DEFAULT_REGION=us-east-1 \
    -e EP="$ep" "$@" amazon/aws-cli /smoke/"$script"
}

sm_py_image() {
  [ "$(docker image inspect -f '{{index .Config.Labels "smoke.tools"}}' "$SMOKE_PREFIX-py" 2>/dev/null)" = 2 ] && return 0
  # curl (>= 7.75, --aws-sigv4) for admin.sh; argon2-cffi + cryptography for the few madmin bodies that are encrypted (madmin_enc.py)
  printf 'FROM python:3.12-slim\nLABEL smoke.tools=2\nRUN apt-get update -qq && apt-get install -y -qq --no-install-recommends curl >/dev/null && rm -rf /var/lib/apt/lists/*\nRUN pip install -q --no-cache-dir boto3 requests crc32c paramiko pyjwt cryptography argon2-cffi\n' | docker build -q -t "$SMOKE_PREFIX-py" - >/dev/null
}

sm_py() { # sm_py script.py endpoint [args...]
  local script="$1" ep="$2"; shift 2
  sm_py_image
  docker run --rm --network "$SMOKE_NET" -v "$SMOKE_DIR_WIN:/smoke:ro" -e EP="$ep" -e AK=$SMOKE_USER -e SK=$SMOKE_PASS \
    "${SM_PYENV[@]}" "$SMOKE_PREFIX-py" python -u /smoke/"$script" "$@"
}

sm_cleanup() {
  docker ps -aq --filter "name=$SMOKE_PREFIX-" | xargs -r docker rm -f >/dev/null 2>&1
  docker volume ls -q --filter "name=$SMOKE_PREFIX-" | xargs -r docker volume rm -f >/dev/null 2>&1
  docker network rm "$SMOKE_NET" >/dev/null 2>&1
  [ -n "${S3LITE_SMOKE_RAM_DIR:-}" ] && [ -d "$S3LITE_SMOKE_RAM_DIR" ] && command docker run --rm -v "$S3LITE_SMOKE_RAM_DIR:/r" alpine sh -c "rm -rf /r/$SMOKE_PREFIX-*" >/dev/null 2>&1
  true
}

# ---- wave 2 helpers -------------------------------------------------------------------------------------------------------
# sm_w2 script.py endpoint [args...]: python client of a wave 2 scenario (w2lib.py: boto3 + admin REST calls through admin.sh).
# Extra docker run options: SM_PYENV array (e.g. -e K=V, -v vol:/mnt).
sm_w2() {
  local script="$1" ep="$2"; shift 2
  sm_py_image
  docker run --rm --network "$SMOKE_NET" -v "$SMOKE_DIR_WIN:/smoke:ro"     -e EP="$ep" -e AK=$SMOKE_USER -e SK=$SMOKE_PASS "${SM_PYENV[@]}" "$SMOKE_PREFIX-py" python -W ignore -u /smoke/"$script" "$@"
}

# sm_admin METHOD PATH [QUERY] [BODYFILE|-]: one signed admin REST call (curl --aws-sigv4, scripts/smoke/admin.sh) against
# $SM_ADMIN_EP; prints the response body, then the line "HTTP <status>". BODYFILE '-' reads the body from stdin.
sm_admin() {
  sm_py_image
  docker run --rm -i --network "$SMOKE_NET" -v "$SMOKE_DIR_WIN:/smoke:ro" -e EP="${SM_ADMIN_EP:?set SM_ADMIN_EP}" -e AK=$SMOKE_USER -e SK=$SMOKE_PASS     "$SMOKE_PREFIX-py" sh /smoke/admin.sh "$@" 2>&1
}

# sm_helper NAME script.py [-e K=V]...: a background python helper container (webhook receiver, fake OIDC provider)
sm_helper() {
  local name="$SMOKE_PREFIX-$1" script="$2"; shift 2
  sm_py_image
  docker rm -f "$name" >/dev/null 2>&1
  docker run -d --name "$name" --network "$SMOKE_NET" -v "$SMOKE_DIR_WIN:/smoke:ro" -e HOST="$name" "$@" "$SMOKE_PREFIX-py" python -u /smoke/"$script" >/dev/null
}

# sm_wait_http URL [seconds]: wait until a plain http GET answers (any status) from inside the network
sm_wait_http() {
  local i; for i in $(seq 1 "${2:-60}"); do
    docker run --rm --network "$SMOKE_NET" alpine wget -q -S -O /dev/null "$1" 2>&1 | grep -q 'HTTP/' && return 0
    sleep 1; done; return 1
}

# sm_ready_api NAME [seconds]: sm_wait_ready + sm_wait_api, logs and a message on failure
sm_ready_api() {
  sm_wait_ready "$1" "${2:-120}" && sm_wait_api "$1" && return 0
  sm_logs "$1" "wait_$1"; tail -20 "$SMOKE_OUT/wait_$1.log"; return 1
}
