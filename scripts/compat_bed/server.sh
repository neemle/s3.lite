# The server processes of the compatibility bed: environment, start, readiness, clean stop, the reading of their logs.
# Sourced after client.sh. A server is a child of the shell that started it, so these run in that shell, never in $(...).

ROOT_USER=bedroot
ROOT_PASSWORD=bedrootsecret1
ROOT=$ROOT_USER:$ROOT_PASSWORD
KMS_KEY=bed-key:MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=
CERTS=${CERTS:-/tmp/bed-certs}
# the compatibility profile name: line 1 of tests/fixtures/vendor_compat.txt (the one place it is written)
PROFILE_FILE=${PROFILE_FILE:-/profile.txt}
SERVER_PIDS=()

# server_env <original|ours> <port> <with KMS: 0|1>: sets SERVER_ENV
server_env() {
  local kind=$1 entry
  SERVER_ENV=(
    "PATH=$PATH" "HOME=/tmp/home-$1-$2" "MINIO_ROOT_USER=$ROOT_USER" "MINIO_ROOT_PASSWORD=$ROOT_PASSWORD" MINIO_CI_CD=1
    MINIO_BROWSER=off MINIO_UPDATE=off MINIO_CALLHOME_ENABLE=off MINIO_COMPRESSION_ENABLE=on
    MINIO_COMPRESSION_EXTENSIONS=.txt,.log MINIO_COMPRESSION_MIME_TYPES=text/csv MINIO_NOTIFY_WEBHOOK_ENABLE_BED=on
    MINIO_NOTIFY_WEBHOOK_ENDPOINT_BED=http://127.0.0.1:9/
  )
  [ "$3" = 0 ] || SERVER_ENV+=("MINIO_KMS_SECRET_KEY=$KMS_KEY" MINIO_COMPRESSION_ALLOW_ENCRYPTION=on)
  [ "$kind" = ours ] || return 0
  # this server reads its own names only: it does not take the original's variables
  for entry in "${!SERVER_ENV[@]}"; do
    case ${SERVER_ENV[$entry]} in MINIO_*) SERVER_ENV[$entry]=S3LITE_${SERVER_ENV[$entry]#MINIO_} ;; esac
  done
  if [ -n "${OURS_ENV+x}" ]; then
    read -ra entry <<<"$OURS_ENV"
    SERVER_ENV+=("${entry[@]}")
  else
    SERVER_ENV+=("VENDOR_COMPAT=$(head -n 1 "$PROFILE_FILE" | tr -d '\r')")
  fi
}

# server_start <original|ours> <binary> <port> <with KMS: 0|1> <log> <drive>...: sets SERVER_PID
server_start() {
  local kind=$1 binary=$2 port=$3 kms=$4 log=$5 spec
  shift 5
  spec=$1
  [ $# = 1 ] || spec="$(dirname "$1")/d{1...$#}"
  server_env "$kind" "$port" "$kms"
  mkdir -p "/tmp/home-$kind-$port" "$(dirname "$log")"
  printf '==== start %s\n' "$kind" >>"$log"
  env -i "${SERVER_ENV[@]}" "$binary" server "$spec" --address "127.0.0.1:$port" --certs-dir "$CERTS" >>"$log" 2>&1 &
  SERVER_PID=$!
  SERVER_PIDS+=("$SERVER_PID")
}

# server_wait <pid> <port> <log> [seconds]: until the server answers a signed listing of its buckets
server_wait() {
  local pid=$1 port=$2 log=$3 end=$((SECONDS + ${4:-180})) status
  while [ "$SECONDS" -lt "$end" ]; do
    kill -0 "$pid" 2>/dev/null || { echo "the server exited during start, see $log" >&2; return 1; }
    status=$(fetch "https://127.0.0.1:$port" "$ROOT" GET / /dev/null /dev/null 2>/dev/null) || status=none
    if [ "$status" = 200 ]; then
      sleep 2 # IAM and bucket settings load right after the first answers
      return 0
    fi
    sleep 0.5
  done
  echo "the server is not ready (last status $status), see $log" >&2
  return 1
}

# server_stop <pid>: SIGTERM and wait; sets STOP_CODE to the exit code, or "killed" when it had to be killed
server_stop() {
  local pid=$1 end=$((SECONDS + ${STOP_SECONDS:-90})) other left=()
  STOP_CODE=
  kill -TERM "$pid" 2>/dev/null || true
  while kill -0 "$pid" 2>/dev/null; do
    if [ "$SECONDS" -ge "$end" ]; then
      kill -KILL "$pid" 2>/dev/null || true
      STOP_CODE=killed
      break
    fi
    sleep 0.2
  done
  if wait "$pid" 2>/dev/null; then STOP_CODE=${STOP_CODE:-0}; else other=$?; STOP_CODE=${STOP_CODE:-$other}; fi
  for other in "${SERVER_PIDS[@]}"; do [ "$other" = "$pid" ] || left+=("$other"); done
  SERVER_PIDS=("${left[@]}")
}

# stop_writers: kills what is still running beside the case, with everything it started, and waits until it is gone. A job
# that leads a process group of its own is such a writer; a server leads none and is stopped by its pid. Nothing of a case
# may still write when the next one serves the same port
stop_writers() {
  local listed pid i
  listed=$(jobs -p)
  for pid in $listed; do
    kill -KILL -- "-$pid" 2>/dev/null || continue
    wait "$pid" 2>/dev/null || true
    for ((i = 0; i < 100; i++)); do
      kill -0 -- "-$pid" 2>/dev/null || break
      sleep 0.1
    done
  done
}

# the end of a case, after a failure too
stop_leftovers() {
  local pid
  # a second writer that fails now must not end the clean-up
  trap '' TERM
  stop_writers
  for pid in "${SERVER_PIDS[@]}"; do
    kill -KILL "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
  done
  SERVER_PIDS=()
}

# scan_log <file>: {"panics": n, "error lines": {first 200 characters: times}}
scan_log() {
  [ -f "$1" ] || { echo "no log $1" >&2; return 2; }
  LC_ALL=C.UTF-8 awk '
    { low = tolower($0) }
    index(low, "panicked") || index($0, "panic:") == 1 || (index(low, "thread \047") && index(low, "panic")) { panics++ }
    low ~ /^(error|fatal)/ || (index(low, "api: ") == 1 && !index(low, "://")) || index(low, " error:") ||
      index(low, "\"level\":\"error\"") { errors[substr($0, 1, 200)]++ }
    END { print panics + 0; for (line in errors) printf "%d\t%s\n", errors[line], line }' "$1" |
    jq -cRn '[inputs] as $lines
      | {panics: ($lines[0] | tonumber),
         "error lines": ($lines[1:] | map(split("\t") | {key: (.[1:] | join("\t")), value: (.[0] | tonumber)})
           | from_entries)}'
}
