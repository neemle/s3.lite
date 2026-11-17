#!/usr/bin/env bash
# SFTP differential test (DOS-83): run the same scripts against the Go reference server and the Rust server in Docker
# and diff the transcripts and the resulting objects.
#   scripts/sftp_diff.sh [scenario...]     (default: probe ossh perms cert algos ldap many large startup)
#     probe   raw SFTP v3 client (examples/sftp_probe.rs): exact paths, status codes / messages, attributes, listings
#     ossh    OpenSSH `sftp -b` batch (client side quirks included: it stats the destination before every put)
#     perms   read-only / read-write users, service accounts (`user=svc`), wrong passwords, `=ldap` without LDAP
#     cert    trusted-user-ca-key with ed25519 / ecdsa / rsa CAs, disable-password-auth, expired and foreign principals
#     algos   kex / cipher / mac algorithm lists, RSA / ECDSA host keys        ldap  openldap users, `user`, `user=ldap`
#     many    250 objects (READDIR paging) and an upload cut off mid transfer   large  100 MiB through the probe
#     startup argument errors (missing / unreadable keys, bad address, bogus algorithms, port in use)
#     large_ossh (timing only, not in the default list)
# Needs the images silo-dev (OpenSSH client, python3), alpine, osixia/openldap:1.5.0, .check/go_bin/silo-go, the Rust
# binary and the probe example in the cargo target volume
#   (SILO_TARGET_VOL=silo-target-sftp scripts/dk.sh cargo build --bin s3lite --example sftp_probe)
# and the admin_types helper: ADMTOOL=$PWD/.check/admtool/admtool (scripts/sftp_diff/admtool/build.sh builds it).
# KINDS=go (or rust) runs one server only. Results: .check/sftp_out/<scenario>.{go,rust}.txt, <scenario>.diff.
# Everything created here (network s3lite-sftp-net, volume s3lite-sftp-keys, containers s3lite-sftp-*) is removed at the end;
# no host ports are published.
set -uo pipefail
cd "$(dirname "$0")/.."
export MSYS_NO_PATHCONV=1
SRC="$PWD"; SEP=/
if command -v cygpath >/dev/null 2>&1; then SRC="$(cygpath -w "$PWD")"; SEP='\'; fi
p() { echo "${SRC}${SEP}${1//\//$SEP}"; }
NET=s3lite-sftp-net KEYS=s3lite-sftp-keys TARGET_VOL="${SILO_TARGET_VOL:-silo-target-sftp}"
OUT=.check/sftp_out; mkdir -p "$OUT"
ADMTOOL="${ADMTOOL:?set ADMTOOL to the admin_types helper binary (build it with scripts/sftp_diff/admtool/build.sh)}"
RK=s3lite RS=s3litesecret123
CLIENT=(docker run --rm --network $NET -v "$KEYS:/keys" -v "$(p scripts/sftp_diff):/sd:ro" -v "$ADMTOOL:/usr/local/bin/admtool:ro" -v "$TARGET_VOL:/cargo-target:ro" ${S3LITE_DEV_IMAGE:-silo-dev})

cleanup() { docker rm -f s3lite-sftp-go s3lite-sftp-rust s3lite-sftp-ldap >/dev/null 2>&1; }
setup() {
  docker network inspect $NET >/dev/null 2>&1 || docker network create $NET >/dev/null
  docker volume inspect $KEYS >/dev/null 2>&1 || docker volume create $KEYS >/dev/null
  "${CLIENT[@]}" bash /sd/keys.sh
}
teardown() { cleanup; docker network rm $NET >/dev/null 2>&1; docker volume rm -f $KEYS >/dev/null 2>&1; }

# start_server <go|rust> [server flags...]  -> container s3lite-sftp-<kind>, waits until the S3 port answers
start_server() {
  local kind=$1; shift
  docker rm -f s3lite-sftp-$kind >/dev/null 2>&1
  local common=(-d --name s3lite-sftp-$kind --network $NET -e MINIO_ROOT_USER=$RK -e MINIO_ROOT_PASSWORD=$RS -v "$KEYS:/keys:ro" "${SRV_ENV[@]}")
  if [ "$kind" = go ]; then
    docker run "${common[@]}" -v "$(p .check/go_bin):/bin/gobin:ro" alpine /bin/gobin/silo-go server /data --address :9000 "$@" >/dev/null
  else
    docker run "${common[@]}" -e RUST_BACKTRACE=1 -v "$TARGET_VOL:/cargo-target:ro" -e S3LITE_SYS_DIR=.minio.sys -e S3LITE_INTERNAL_META_PREFIX=x-minio-internal- ${S3LITE_DEV_IMAGE:-silo-dev} /cargo-target/${S3LITE_TARGET_SUBDIR:+$S3LITE_TARGET_SUBDIR/}debug/s3lite server /data --address :9000 "$@" >/dev/null
  fi
  for _ in $(seq 1 60); do
    "${CLIENT[@]}" bash -c "exec 3<>/dev/tcp/s3lite-sftp-$kind/9000" >/dev/null 2>&1 && return 0
    sleep 1
  done
  echo "server $kind did not start"; docker logs s3lite-sftp-$kind 2>&1 | tail -20; return 1
}
SRV_ENV=()
# client <kind> <label> <user> <auth> <batch> [ssh opts]
client() { local kind=$1; shift; "${CLIENT[@]}" bash /sd/client.sh "$1" s3lite-sftp-$kind 8022 9000 "${@:2}"; }
# dump <kind> -> objects as the root user sees them
dump() { "${CLIENT[@]}" admtool s3lite-sftp-$1:9000 $RK $RS dump; }
adm() { local kind=$1; shift; "${CLIENT[@]}" admtool s3lite-sftp-$kind:9000 $RK $RS "$@"; }
logs_of() { docker logs s3lite-sftp-$1 2>&1 | grep -iE "sftp|ssh|panic" | sed -E 's/^[0-9T:.Z-]+ //' | head -${2:-20}; }

# scenario <name> <kind> : defined below as scenario_<name>; transcripts go to $OUT/<name>.<kind>.txt
run_scenario() {
  local name=$1 kind
  for kind in ${KINDS:-go rust}; do
    cleanup
    "scenario_$name" $kind > "$OUT/$name.$kind.txt" 2>&1
    docker logs s3lite-sftp-$kind > "$OUT/$name.$kind.server.log" 2>&1
    cleanup
  done
  [ -z "${KINDS:-}" ] || return 0
  if diff -u "$OUT/$name.go.txt" "$OUT/$name.rust.txt" > "$OUT/$name.diff"; then echo "== $name: IDENTICAL"; else echo "== $name: DIFFERENT (see $OUT/$name.diff)"; fi
}

. "$(dirname "$0")/sftp_diff/scenarios.sh"

main() {
  trap teardown EXIT
  setup || exit 1
  local list=("$@"); [ ${#list[@]} -gt 0 ] || list=(probe ossh perms cert algos ldap many large startup)
  for s in "${list[@]}"; do run_scenario "$s"; done
}
main "$@"
