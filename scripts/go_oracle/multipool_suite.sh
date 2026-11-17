#!/usr/bin/env bash
# DOS-83: multi-pool volumes, decommission, rebalance, heal tracker, pool expansion: Go reference (.check/go_bin/silo-go) vs the Rust
# port on the same drives.  Usage: multipool_suite.sh <mode> [args]   (results: .check/pools/, summary by hand in .check/multipool_go_vs_rust.md)
#   prep                 build the helper python image (boto3 + msgpack), the data directory scratch dir
#   gen                  Go on 2 pools (/data/p1/d{1...4} /data/p2/d{1...4}, EC 2+2 each): populate (mp_gen.py), manifest, clean stop, export gen.tar
#   a                    clean stop copy: Go and Rust on the same drives: manifests (listings, GET/HEAD), usage, heal; Go on the Rust-touched copy
#   b-clean              decommission pool 1 on Go to completion, then Rust on it; Go on the Rust-touched copy
#   b-kill               decommission pool 1 on Go, kill -9 half way; Rust resumes (state/status), then Go continues on the Rust-touched copy
#   b-kill-go            same state: Go resumes (reference for Rust's behaviour)
#   c                    rebalance start/stop on Go, Rust continues (rebalance.bin), then Go again
#   d                    drive replaced mid-run (wipe d3 of pool 1): heal tracker and MRF, Go vs Rust
#   fn <function> ...    call one helper function (start, stop, load_tar, adm, ...)
#   e                    expansion: single pool Go volume + second pool, Go and Rust start on both
# Env: RUST_BIN (default /cargo-target/debug/s3lite), TARGET_VOL (default silo-target-pools).  Docker only; ports are not published.
set -uo pipefail
cd "${MP_ROOT:-$(dirname "$0")/../..}"
export MSYS_NO_PATHCONV=1
SRC="$PWD"
if command -v cygpath >/dev/null 2>&1; then SRC="$(cygpath -w "$PWD")"; SEP='\'; else SEP='/'; fi
p() { echo "${SRC}${SEP}${1//\//$SEP}"; }
MODE="${1:-}"; shift || true
NET=s3lite-oracle-net
OUT="${OUT:-.check/pools}"; mkdir -p "$OUT"; CHK=/chk/${OUT#.check/}
KMSKEY="oracle-key:MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY="
RUST_BIN="${RUST_BIN:-/cargo-target/debug/s3lite}"
TARGET_VOL="${TARGET_VOL:-silo-target-pools}"
BOOT_TIMEOUT="${BOOT_TIMEOUT:-180}"
D4='/data/p1/d{1...4}'; D4B='/data/p2/d{1...4}'
POOL1="${POOL1:-$D4}"; POOL2="${POOL2:-$D4B}"
PYIMG=s3lite-mp-py

py() { docker run --rm -i --network $NET -e MP_SCALE="${MP_SCALE:-1}" -v "$(p scripts/go_oracle):/py:ro" -v "$(p .check):/chk" -w /py $PYIMG python -X utf8 "$@"; }
pyvol() { local vol="$1"; shift; docker run --rm -i -v "$vol:/data:ro" ${MPX:-} -v "$(p scripts/go_oracle):/py:ro" -v "$(p .check):/chk" -w /py $PYIMG python -X utf8 "$@"; }

ready_py() {
  py - >/dev/null 2>&1 <<PYEOF
import urllib3, requests, sys
urllib3.disable_warnings()
try:
    sys.exit(0 if requests.get("https://$1:9000/minio/health/ready", verify=False, timeout=2).status_code == 200 else 1)
except Exception:
    sys.exit(1)
PYEOF
}
wait_ready() { # wait_ready <name> <timeout>
  local i
  for ((i = 0; i < $2; i++)); do
    [ "$(docker inspect -f '{{.State.Running}}' "$1" 2>/dev/null)" = true ] || { echo "server $1 not running"; return 1; }
    ready_py "$1" && return 0
    sleep 1
  done
  echo "server $1 not ready"; return 1
}

# start <go|rust> <name> <vol> [server args...]   (default args: the two pools)
start() {
  local kind="$1" name="$2" vol="$3"; shift 3
  local args=("$@"); [ ${#args[@]} -eq 0 ] && args=("$POOL1" "$POOL2")
  docker rm -f "$name" >/dev/null 2>&1
  local envs=(-e MINIO_ROOT_USER=oracleroot -e MINIO_ROOT_PASSWORD=oraclerootsecret -e MINIO_KMS_SECRET_KEY="$KMSKEY" -e MINIO_CI_CD=1
              -e MINIO_SCANNER_SPEED="${SCANNER_SPEED:-fastest}" -e MINIO_SCANNER_CYCLE="${SCANNER_CYCLE:-15s}" ${EXTRA_ENV:-})
  local pre=() wrap=() bin
  if [ "${LOOP:-}" = 1 ]; then  # pool 1 on a size limited ext4 loop image (/data/p1.img), mounted by the container itself
    pre=(--privileged --entrypoint sh)
    wrap=(-c 'mkdir -p /data/p1 && mount -o loop /data/p1.img /data/p1 && exec "$@"' sh)
  fi
  if [ "$kind" = go ]; then
    docker run -d --name "$name" --network $NET -v "$vol:/data" -v s3lite-oracle-certs:/certs:ro -v "$(p .check/go_bin):/bin/gobin:ro"       "${envs[@]}" "${pre[@]}" alpine "${wrap[@]}" /bin/gobin/silo-go server "${args[@]}" --address :9000 --console-address :9001 --certs-dir /certs >/dev/null
  else
    docker run -d --name "$name" --network $NET -v "$vol:/data" -v s3lite-oracle-certs:/certs:ro -v "$TARGET_VOL:/cargo-target:ro"       "${envs[@]}" -e RUST_BACKTRACE=1 "${pre[@]}" -e S3LITE_SYS_DIR=.minio.sys -e S3LITE_INTERNAL_META_PREFIX=x-minio-internal- ${S3LITE_DEV_IMAGE:-silo-dev} "${wrap[@]}" "$RUST_BIN" server "${args[@]}" --address :9000 --console-address :9001 --certs-dir /certs >/dev/null
  fi
  if ! wait_ready "$name" "$BOOT_TIMEOUT"; then
    echo "!! $name did not become ready; last log lines:"; docker logs --tail 40 "$name" 2>&1 | cut -c1-300; return 1
  fi
}
stop() { # stop <name> <label>: clean stop, keep the log
  docker stop -t 120 "$1" >/dev/null; echo "$2 clean stop exit code: $(docker inspect -f '{{.State.ExitCode}}' "$1")"
  docker logs "$1" > "$OUT/$2.server.log" 2>&1; docker rm "$1" >/dev/null
}
kill9() { docker kill -s KILL "$1" >/dev/null; docker logs "$1" > "$OUT/$2.server.log" 2>&1; docker rm "$1" >/dev/null; echo "$2 killed (SIGKILL)"; }
LOOPIMG=s3lite-mp-loop
LOOP_SIZE="${LOOP_SIZE:-300}"
loop_sh() { # loop_sh <vol> <ro|rw> <command>: run a command in a container where pool 1 (the loop image of the volume) is mounted
  docker run --rm -i --privileged -v "$1:/data" $LOOPIMG sh -c "mkdir -p /data/p1 && mount -o loop$([ $2 = ro ] && echo ,ro) /data/p1.img /data/p1 && $3"
}
load_tar() { # LOOP=1: pool 1 goes into a fresh size limited ext4 image /data/p1.img
  docker volume rm -f "$2" >/dev/null 2>&1; docker volume create "$2" >/dev/null
  if [ "${LOOP:-}" = 1 ]; then
    docker run --rm -i --privileged -v "$2:/data" $LOOPIMG sh -c "truncate -s ${LOOP_SIZE}M /data/p1.img && mkfs.ext4 -q -F -N 60000 /data/p1.img && mkdir -p /data/p1 && mount -o loop /data/p1.img /data/p1 && tar -xf - -C /data && umount /data/p1" < "$1"
  else
    docker run --rm -i -v "$2:/data" alpine tar -xf - -C /data < "$1"
  fi
}
export_vol() {
  if [ "${LOOP:-}" = 1 ]; then loop_sh "$1" ro "tar -C /data -cf - p1 p2" > "$2"
  else docker run --rm -v "$1:/data:ro" alpine tar -C /data -cf - . > "$2"; fi
}
rmvols() { for v in "$@"; do docker volume rm -f "$v" >/dev/null 2>&1; done; }
adm() { local ep="$1"; shift; py mp_admin.py "https://$ep:9000" "$@"; }
manifest() { py mp_manifest.py "https://$1:9000" "$CHK/$2.manifest.json" 2>&1 | tail -1; }
state() {
  if [ "${LOOP:-}" = 1 ]; then  # decode from a plain copy of the data (the loop image is only the container's pool 1 file system)
    export_vol "$1" "$OUT/_state_$2.tar"; (unset LOOP; load_tar "$OUT/_state_$2.tar" "s3lite-mp-state-$2"; pyvol "s3lite-mp-state-$2" mp_state.py /data "$CHK/$2.state.json" | tail -1; rmvols "s3lite-mp-state-$2"; rm -f "$OUT/_state_$2.tar")
  else pyvol "$1" mp_state.py /data "$CHK/$2.state.json" | tail -1; fi
}
cmp_json() { py compare_manifests.py "$CHK/$1" "$CHK/$2" | tee "$OUT/$3.diff.txt" | tail -${4:-40}; echo "(full diff: $OUT/$3.diff.txt)"; }
heal() { docker run --rm --network $NET -v "$(p .check/go_bin):/b:ro" alpine /b/oracle-admin "https://$1:9000" oracleroot oraclerootsecret heal; }
usage_wait() { # usage_wait <name> <out.json>: wait for a data usage snapshot that has objects, save admin datausageinfo
  local i
  for ((i = 0; i < ${USAGE_WAIT:-90}; i++)); do
    adm "$1" usage > "$OUT/$2.raw" 2>&1
    if grep -q '"objectsCount": *[1-9]\|"objectsCount":[1-9]' "$OUT/$2.raw"; then return 0; fi
    sleep 2
  done
  return 1
}

count_objs() { # count_objs <vol> <pool dir>: object xl.meta files below a pool (.minio.sys excluded)
  if [ "${LOOP:-}" = 1 ]; then loop_sh "$1" ro "find /data/$2 -name xl.meta -not -path '*/.minio.sys/*' | wc -l"
  else docker run --rm -v "$1:/data:ro" alpine sh -c "find /data/$2 -name xl.meta -not -path '*/.minio.sys/*' | wc -l"; fi; }
status_json() { adm "$1" status "$2" | sed '1s/^HTTP [0-9]* //'; }
status_wait() { # status_wait <name> <pool> <timeout s> <out>: poll until complete / failed / canceled
  local i
  for ((i = 0; i < $3; i += 3)); do
    status_json "$1" "$2" > "$4" 2>&1
    grep -q '"complete": *true\|"failed": *true\|"canceled": *true' "$4" && return 0
    sleep 3
  done
  return 1
}
# decom_kill_state <vol> <out-label> <go|rust> : start <kind> on the volume, start decommission of pool 1, SIGKILL after $KILL_AFTER s
decom_kill() {
  local kind="$1" vol="$2" label="$3" t0 st cn
  cn=mp$kind-${label//_/-}   # no underscore in the container (= host) name: it is not a valid host name
  start $kind $cn $vol || return 1
  adm $cn decom "$POOL1" | tee "$OUT/$label.decom_start.txt"
  t0=$SECONDS
  while ((SECONDS - t0 < ${KILL_AFTER:-40})); do
    sleep 4; st=$(status_json $cn "$POOL1" 2>&1)
    echo "  [$((SECONDS - t0))s] $(echo "$st" | tr -d '[:space:]' | cut -c1-260)"
    echo "$st" | grep -q '"complete": *true' && { echo "!! decommission completed before the kill: use a larger data set / smaller KILL_AFTER"; break; }
  done
  status_json $cn "$POOL1" > "$OUT/$label.status_at_kill.json" 2>&1
  kill9 $cn $label
}

tmpfs_vol() { # tmpfs_vol <name> <size>: size limited volume that survives container restarts (a holder container keeps the mount alive)
  docker rm -f "$1-holder" >/dev/null 2>&1; docker volume rm -f "$1" >/dev/null 2>&1
  docker volume create --driver local --opt type=tmpfs --opt device=tmpfs --opt "o=size=$2,mode=1777" "$1" >/dev/null
  docker run -d --name "$1-holder" -v "$1:/h" alpine sleep 1000000 >/dev/null
}
tmpfs_rm() { docker rm -f "$1-holder" >/dev/null 2>&1; docker volume rm -f "$1" >/dev/null 2>&1; }
rebal_wait() { # rebal_wait <name> <timeout s> <out>: poll rebalance status until no pool is Started any more
  local i
  for ((i = 0; i < $2; i += 4)); do
    adm "$1" rebal-status | sed '1s/^HTTP [0-9]* //' > "$3" 2>&1
    grep -q '"status": *"Started"' "$3" || { grep -q '"status"' "$3" && return 0; }
    sleep 4
  done
  return 1
}
snap_tracker() { # snap_tracker <container> <label> <timeout s>: copy the healing tracker of p1/d3 while it exists (first/last), return once it is gone
  local i seen=0 f=/data/p1/d3/.minio.sys/buckets/.healing.bin
  for ((i = 0; i < $3 * 2; i++)); do
    if docker exec "$1" sh -c "test -s $f" 2>/dev/null; then
      docker exec "$1" cat $f > "$OUT/$2.tracker_cur.bin" 2>/dev/null
      if [ -s "$OUT/$2.tracker_cur.bin" ]; then
        [ $seen = 0 ] && cp "$OUT/$2.tracker_cur.bin" "$OUT/$2.tracker_first.bin"
        cp "$OUT/$2.tracker_cur.bin" "$OUT/$2.tracker_last.bin"; seen=1
      fi
    elif [ $seen = 1 ]; then echo "tracker gone after ~$((i / 2)) s (snapshots: $2.tracker_first/last.bin)"; return 0; fi
    sleep 0.5
    [ $seen = 0 ] && ((i > 120)) && break
  done
  echo "!! tracker for $2 seen=$seen at timeout"; return 1
}

case "$MODE" in
lib) return 0 ;;   # source this file for the helper functions: MP_LIB=1 . multipool_suite.sh lib
prep)
  printf 'FROM s3lite-oracle-py\nRUN pip install --no-cache-dir msgpack\n' | docker build -q -t $PYIMG -
  printf 'FROM alpine\nRUN apk add --no-cache e2fsprogs\n' | docker build -q -t $LOOPIMG - ;;
gen)
  vol=s3lite-mp-gen; docker volume rm -f $vol >/dev/null 2>&1; docker volume create $vol >/dev/null
  start go mpgo-gen $vol || exit 1
  py mp_gen.py https://mpgo-gen:9000 2>&1 | tail -3
  manifest mpgo-gen gen_go
  stop mpgo-gen gen_go
  export_vol $vol "$OUT/gen.tar"; state $vol gen
  rmvols $vol; ls -la "$OUT/gen.tar" ;;
a)
  # clean stop copy: Go and Rust on identical drives, then Go on what Rust left behind
  for kind in go rust; do
    vol=s3lite-mp-a-$kind; load_tar "$OUT/gen.tar" $vol
    start $kind mp$kind-a $vol || exit 1
    manifest mp$kind-a a_$kind
    usage_wait mp$kind-a a_$kind.usage || echo "!! $kind: no usage snapshot"
    sed '1s/^HTTP [0-9]* //' "$OUT/a_$kind.usage.raw" > "$OUT/a_$kind.usage.json"
    adm mp$kind-a pools > "$OUT/a_$kind.pools.txt"
    heal mp$kind-a > "$OUT/a_$kind.heal.txt" 2>&1
    manifest mp$kind-a a_${kind}_afterheal
    stop mp$kind-a a_$kind; state $vol a_$kind
    echo "panics in $kind log: $(grep -c panicked "$OUT/a_$kind.server.log")"
  done
  echo "--- listings / GET / HEAD: Go vs Rust"; cmp_json a_go.manifest.json a_rust.manifest.json a_manifest
  echo "--- after deep heal"; cmp_json a_go_afterheal.manifest.json a_rust_afterheal.manifest.json a_manifest_heal 10
  echo "--- usage"; cmp_json a_go.usage.json a_rust.usage.json a_usage 20
  echo "--- pools"; diff "$OUT/a_go.pools.txt" "$OUT/a_rust.pools.txt" | cut -c1-300
  echo "--- heal output"; diff "$OUT/a_go.heal.txt" "$OUT/a_rust.heal.txt" | head -20; head -8 "$OUT/a_go.heal.txt"
  echo "--- state (pool.bin, tree, format): Go-written vs Rust-written"; cmp_json a_go.state.json a_rust.state.json a_state 30
  # Go on the Rust-touched drives
  export_vol s3lite-mp-a-rust "$OUT/a_rust.tar"
  vol=s3lite-mp-a-gor; load_tar "$OUT/a_rust.tar" $vol
  start go mpgo-a2 $vol || exit 1
  manifest mpgo-a2 a_gor; stop mpgo-a2 a_gor
  echo "--- Go on Rust-touched vs Go"; cmp_json a_go_afterheal.manifest.json a_gor.manifest.json a_gor 20
  rmvols s3lite-mp-a-go s3lite-mp-a-rust s3lite-mp-a-gor ;;
b-clean)
  # decommission pool 1 on Go to completion, then Rust on the finished state, then Go on the Rust-touched drives
  vol=s3lite-mp-b; load_tar "$OUT/gen.tar" $vol
  start go mpgo-b $vol || exit 1
  adm mpgo-b decom "$POOL1"
  status_wait mpgo-b "$POOL1" 900 "$OUT/b_go.status_final.json" || echo "!! decommission did not finish"
  cat "$OUT/b_go.status_final.json" | tr -d '[:space:]' | cut -c1-400; echo
  adm mpgo-b pools | sed '1s/^HTTP [0-9]* //' > "$OUT/b_go.pools.json"
  manifest mpgo-b b_go
  usage_wait mpgo-b b_go.usage; sed '1s/^HTTP [0-9]* //' "$OUT/b_go.usage.raw" > "$OUT/b_go.usage.json"
  stop mpgo-b b_go; export_vol $vol "$OUT/b_go.tar"; state $vol b_go
  echo "objects left in pool 1: $(count_objs $vol p1) / pool 2: $(count_objs $vol p2)"
  echo "--- Go after decommission vs Go before (data must be unchanged)"; cmp_json gen_go.manifest.json b_go.manifest.json b_go_vs_gen 15
  load_tar "$OUT/b_go.tar" s3lite-mp-b-rust
  start rust mprust-b s3lite-mp-b-rust || exit 1
  status_json mprust-b "$POOL1" > "$OUT/b_rust.status_final.json"; adm mprust-b pools | sed '1s/^HTTP [0-9]* //' > "$OUT/b_rust.pools.json"
  manifest mprust-b b_rust
  usage_wait mprust-b b_rust.usage; sed '1s/^HTTP [0-9]* //' "$OUT/b_rust.usage.raw" > "$OUT/b_rust.usage.json"
  stop mprust-b b_rust; state s3lite-mp-b-rust b_rust; export_vol s3lite-mp-b-rust "$OUT/b_rust.tar"
  echo "--- status/pools: Go vs Rust"; cmp_json b_go.status_final.json b_rust.status_final.json b_status 10; cmp_json b_go.pools.json b_rust.pools.json b_pools 10
  echo "--- manifest: Go vs Rust"; cmp_json b_go.manifest.json b_rust.manifest.json b_manifest 20
  echo "--- usage"; cmp_json b_go.usage.json b_rust.usage.json b_usage 20
  echo "--- state"; cmp_json b_go.state.json b_rust.state.json b_state 30
  load_tar "$OUT/b_rust.tar" s3lite-mp-b-gor
  start go mpgo-b2 s3lite-mp-b-gor || exit 1
  status_json mpgo-b2 "$POOL1" > "$OUT/b_gor.status_final.json"; manifest mpgo-b2 b_gor; stop mpgo-b2 b_gor
  echo "--- Go on Rust-touched"; cmp_json b_go.status_final.json b_gor.status_final.json b_gor_status 10; cmp_json b_go.manifest.json b_gor.manifest.json b_gor 15
  rmvols s3lite-mp-b s3lite-mp-b-rust s3lite-mp-b-gor ;;
b-kill)
  # decommission pool 1 on Go, SIGKILL half way; Rust takes over (state, status, resume after 3 min), Go continues on the Rust-touched drives
  vol=s3lite-mp-bk; load_tar "$OUT/gen.tar" $vol
  decom_kill go $vol bk_go || exit 1
  export_vol $vol "$OUT/bk_go.tar"; state $vol bk_go
  echo "objects left in pool 1 after the kill: $(count_objs $vol p1)"
  echo "== Rust on the killed state"
  load_tar "$OUT/bk_go.tar" s3lite-mp-bk-rust
  start rust mprust-bk s3lite-mp-bk-rust || exit 1
  status_json mprust-bk "$POOL1" > "$OUT/bk_rust.status_start.json"; adm mprust-bk pools | sed '1s/^HTTP [0-9]* //' > "$OUT/bk_rust.pools_start.json"
  echo "--- status right after start: Go at kill vs Rust"; cmp_json bk_go.status_at_kill.json bk_rust.status_start.json bk_status_start 10
  manifest mprust-bk bk_rust_mid
  echo "-- waiting for the resume (3 minutes after start) and completion"
  status_wait mprust-bk "$POOL1" 1500 "$OUT/bk_rust.status_final.json" || echo "!! Rust decommission did not finish"
  tr -d '[:space:]' < "$OUT/bk_rust.status_final.json" | cut -c1-400; echo
  manifest mprust-bk bk_rust
  stop mprust-bk bk_rust; state s3lite-mp-bk-rust bk_rust; export_vol s3lite-mp-bk-rust "$OUT/bk_rust.tar"
  echo "objects left in pool 1: $(count_objs s3lite-mp-bk-rust p1)"
  echo "--- data after Rust finished vs original"; cmp_json gen_go.manifest.json bk_rust.manifest.json bk_rust_vs_gen 20
  echo "== Go on the Rust-touched state"
  load_tar "$OUT/bk_rust.tar" s3lite-mp-bk-gor
  start go mpgo-bk2 s3lite-mp-bk-gor || exit 1
  status_json mpgo-bk2 "$POOL1" > "$OUT/bk_gor.status.json"; manifest mpgo-bk2 bk_gor; stop mpgo-bk2 bk_gor
  cmp_json bk_rust.status_final.json bk_gor.status.json bk_gor_status 10; cmp_json gen_go.manifest.json bk_gor.manifest.json bk_gor 15
  rmvols s3lite-mp-bk s3lite-mp-bk-rust s3lite-mp-bk-gor ;;
b-kill-go)
  # the killed state resumed by Go (reference for b-kill) and, separately, Rust stopped before the resume and Go continuing after it
  vol=s3lite-mp-bkg; load_tar "$OUT/gen.tar" $vol
  decom_kill go $vol bkg_go || exit 1
  export_vol $vol "$OUT/bkg_go.tar"; state $vol bkg_go
  echo "== Go resumes its own killed state (reference)"
  start go mpgo-bkg2 $vol || exit 1
  status_wait mpgo-bkg2 "$POOL1" 1500 "$OUT/bkg_goresume.status_final.json" || echo "!! Go decommission did not finish"
  tr -d '[:space:]' < "$OUT/bkg_goresume.status_final.json" | cut -c1-400; echo
  manifest mpgo-bkg2 bkg_goresume; stop mpgo-bkg2 bkg_goresume; state $vol bkg_goresume
  echo "== Rust started on the killed state and stopped before the 3 minute resume; Go continues"
  load_tar "$OUT/bkg_go.tar" s3lite-mp-bkg-r
  start rust mprust-bkg s3lite-mp-bkg-r || exit 1
  status_json mprust-bkg "$POOL1" > "$OUT/bkg_rust.status_start.json"
  stop mprust-bkg bkg_rust; state s3lite-mp-bkg-r bkg_rust_stop; export_vol s3lite-mp-bkg-r "$OUT/bkg_rust_stop.tar"
  echo "--- state Go-killed vs after Rust start/stop"; cmp_json bkg_go.state.json bkg_rust_stop.state.json bkg_state_rust_touch 30
  load_tar "$OUT/bkg_rust_stop.tar" s3lite-mp-bkg-gor
  start go mpgo-bkg3 s3lite-mp-bkg-gor || exit 1
  status_wait mpgo-bkg3 "$POOL1" 1500 "$OUT/bkg_gor.status_final.json" || echo "!! Go decommission did not finish"
  manifest mpgo-bkg3 bkg_gor; stop mpgo-bkg3 bkg_gor; state s3lite-mp-bkg-gor bkg_gor
  echo "--- Go resume on own state vs Go resume after Rust touched"; cmp_json bkg_goresume.manifest.json bkg_gor.manifest.json bkg_gor_manifest 15
  cmp_json gen_go.manifest.json bkg_gor.manifest.json bkg_gor_vs_gen 15
  rmvols s3lite-mp-bkg s3lite-mp-bkg-r s3lite-mp-bkg-gor ;;
c-kill)
  # rebalance start on Go (pool 1 on a size limited tmpfs volume is fuller than pool 2), SIGKILL after 20 s; Go and Rust resume from rebalance.bin
  export LOOP=1
  vol=s3lite-mp-c; load_tar "$OUT/gen.tar" $vol
  start go mpgo-c $vol || exit 1
  adm mpgo-c rebal-start | tee "$OUT/c_go.rebal_start.txt"
  sleep ${REBAL_RUN:-20}; adm mpgo-c rebal-status | sed '1s/^HTTP [0-9]* //' > "$OUT/c_go.status_at_kill.json"; tr -d '[:space:]' < "$OUT/c_go.status_at_kill.json" | cut -c1-500; echo
  kill9 mpgo-c c_go; export_vol $vol "$OUT/c_go.tar"; state $vol c_go
  echo "objects: p1 $(count_objs $vol p1) p2 $(count_objs $vol p2)"
  for kind in go rust; do
    vol=s3lite-mp-c-$kind; load_tar "$OUT/c_go.tar" $vol
    start $kind mp$kind-c2 $vol || exit 1
    adm mp$kind-c2 rebal-status | sed '1s/^HTTP [0-9]* //' > "$OUT/c_$kind.status_start.json"
    rebal_wait mp$kind-c2 900 "$OUT/c_$kind.status_final.json" || echo "!! $kind rebalance did not finish"
    tr -d '[:space:]' < "$OUT/c_$kind.status_final.json" | cut -c1-500; echo
    manifest mp$kind-c2 c_$kind; stop mp$kind-c2 c_$kind; state $vol c_$kind
    echo "objects: p1 $(count_objs $vol p1) p2 $(count_objs $vol p2)"
  done
  echo "--- status at start (resume): Go vs Rust"; cmp_json c_go.status_start.json c_rust.status_start.json c_status_start 15
  echo "--- final status"; cmp_json c_go.status_final.json c_rust.status_final.json c_status_final 15
  echo "--- manifest Go vs Rust; vs original"; cmp_json c_go.manifest.json c_rust.manifest.json c_manifest 15; cmp_json gen_go.manifest.json c_rust.manifest.json c_rust_vs_gen 10
  echo "--- state"; cmp_json c_go.state.json c_rust.state.json c_state 30
  export_vol s3lite-mp-c-rust "$OUT/c_rust.tar"; load_tar "$OUT/c_rust.tar" s3lite-mp-c-gor
  start go mpgo-c3 s3lite-mp-c-gor || exit 1
  adm mpgo-c3 rebal-status | sed '1s/^HTTP [0-9]* //' > "$OUT/c_gor.status.json"; manifest mpgo-c3 c_gor; stop mpgo-c3 c_gor
  echo "--- Go on Rust-touched"; cmp_json c_rust.status_final.json c_gor.status.json c_gor_status 10; cmp_json gen_go.manifest.json c_gor.manifest.json c_gor 10
  unset LOOP; rmvols s3lite-mp-c s3lite-mp-c-go s3lite-mp-c-rust s3lite-mp-c-gor ;;
c-stop)
  # rebalance stopped through the admin API on Go; Rust then restarts and stops it, Go continues
  export LOOP=1
  vol=s3lite-mp-cs; load_tar "$OUT/gen.tar" $vol
  start go mpgo-cs $vol || exit 1
  adm mpgo-cs rebal-start | tee "$OUT/cs_go.rebal_start.txt"; sleep ${REBAL_RUN:-15}
  adm mpgo-cs rebal-stop | tee "$OUT/cs_go.rebal_stop.txt"; sleep 5
  adm mpgo-cs rebal-status | sed '1s/^HTTP [0-9]* //' > "$OUT/cs_go.status_stopped.json"; tr -d '[:space:]' < "$OUT/cs_go.status_stopped.json" | cut -c1-500; echo
  stop mpgo-cs cs_go; state $vol cs_go; export_vol $vol "$OUT/cs_go.tar"
  echo "objects: p1 $(count_objs $vol p1) p2 $(count_objs $vol p2)"
  load_tar "$OUT/cs_go.tar" s3lite-mp-cs-r
  start rust mprust-cs s3lite-mp-cs-r || exit 1
  adm mprust-cs rebal-status | sed '1s/^HTTP [0-9]* //' > "$OUT/cs_rust.status_loaded.json"
  echo "--- loaded status: Go (stopped) vs Rust"; cmp_json cs_go.status_stopped.json cs_rust.status_loaded.json cs_status_loaded 15
  sleep 20; echo "objects after 20 s (must not move, it is stopped): p1 $(count_objs s3lite-mp-cs-r p1)"
  adm mprust-cs rebal-start | tee "$OUT/cs_rust.rebal_start.txt"; sleep ${REBAL_RUN:-15}
  adm mprust-cs rebal-status | sed '1s/^HTTP [0-9]* //' > "$OUT/cs_rust.status_running.json"
  adm mprust-cs rebal-stop | tee "$OUT/cs_rust.rebal_stop.txt"; sleep 5
  adm mprust-cs rebal-status | sed '1s/^HTTP [0-9]* //' > "$OUT/cs_rust.status_stopped.json"; tr -d '[:space:]' < "$OUT/cs_rust.status_stopped.json" | cut -c1-500; echo
  manifest mprust-cs cs_rust; stop mprust-cs cs_rust; state s3lite-mp-cs-r cs_rust; export_vol s3lite-mp-cs-r "$OUT/cs_rust.tar"
  echo "objects: p1 $(count_objs s3lite-mp-cs-r p1) p2 $(count_objs s3lite-mp-cs-r p2)"
  load_tar "$OUT/cs_rust.tar" s3lite-mp-cs-gor
  start go mpgo-cs3 s3lite-mp-cs-gor || exit 1
  adm mpgo-cs3 rebal-status | sed '1s/^HTTP [0-9]* //' > "$OUT/cs_gor.status.json"
  adm mpgo-cs3 rebal-start | tee "$OUT/cs_gor.rebal_start.txt"; sleep 10; adm mpgo-cs3 rebal-stop; sleep 3
  manifest mpgo-cs3 cs_gor; stop mpgo-cs3 cs_gor
  echo "--- Go on Rust-touched: status vs Rust's; data vs original"; cmp_json cs_rust.status_stopped.json cs_gor.status.json cs_gor_status 10; cmp_json gen_go.manifest.json cs_gor.manifest.json cs_gor 10
  unset LOOP; rmvols s3lite-mp-cs s3lite-mp-cs-r s3lite-mp-cs-gor ;;
d)
  # drive replaced while the server is stopped (d3 of pool 1 empty): new-drive heal with .healing.bin, Go vs Rust
  for kind in ${KINDS:-go rust}; do
    vol=s3lite-mp-d-$kind; load_tar "$OUT/gen.tar" $vol
    docker run --rm -v $vol:/data alpine sh -c 'rm -rf /data/p1/d3/* /data/p1/d3/.[!.]*; ls -la /data/p1/d3 | head -3'
    start $kind mp$kind-d $vol || exit 1
    snap_tracker mp$kind-d d_$kind 300
    manifest mp$kind-d d_$kind
    heal mp$kind-d > "$OUT/d_$kind.heal.txt" 2>&1
    stop mp$kind-d d_$kind; state $vol d_$kind
    echo "d3 objects: $(count_objs $vol p1/d3) d2 objects: $(count_objs $vol p1/d2)"
  done
  echo "--- trackers (first / last snapshot): Go vs Rust"
  for w in first last; do
    for kind in go rust; do
      [ -s "$OUT/d_$kind.tracker_$w.bin" ] && py mp_unpack.py tracker "$CHK/d_$kind.tracker_$w.bin" "$CHK/d_$kind.tracker_$w.json" 2>&1 | tail -1
    done
    cmp_json d_go.tracker_$w.json d_rust.tracker_$w.json d_tracker_$w 40
  done
  echo "--- manifest Go vs Rust"; cmp_json d_go.manifest.json d_rust.manifest.json d_manifest 15; cmp_json gen_go.manifest.json d_rust.manifest.json d_rust_vs_gen 10
  echo "--- state (tree incl. d3, format.json)"; cmp_json d_go.state.json d_rust.state.json d_state 30
  echo "--- heal output"; diff "$OUT/d_go.heal.txt" "$OUT/d_rust.heal.txt" | head
  export_vol s3lite-mp-d-rust "$OUT/d_rust.tar"; load_tar "$OUT/d_rust.tar" s3lite-mp-d-gor
  start go mpgo-d2 s3lite-mp-d-gor || exit 1; manifest mpgo-d2 d_gor; heal mpgo-d2 > "$OUT/d_gor.heal.txt" 2>&1; stop mpgo-d2 d_gor
  echo "--- Go on the Rust-healed drives"; cmp_json gen_go.manifest.json d_gor.manifest.json d_gor 10; head -5 "$OUT/d_gor.heal.txt"
  rmvols s3lite-mp-d-go s3lite-mp-d-rust s3lite-mp-d-gor ;;
d-kill)
  # killed mid new-drive heal (tracker left behind); the OTHER implementation resumes
  for kind in go rust; do
    other=rust; [ $kind = rust ] && other=go
    vol=s3lite-mp-dk-$kind; load_tar "$OUT/gen.tar" $vol
    docker run --rm -v $vol:/data alpine sh -c 'rm -rf /data/p1/d3/* /data/p1/d3/.[!.]*'
    start $kind mp$kind-dk $vol || exit 1
    for ((i = 0; i < 600; i++)); do
      docker exec mp$kind-dk sh -c 'test -s /data/p1/d3/.minio.sys/buckets/.healing.bin' 2>/dev/null && break; sleep 0.3
    done
    sleep ${DK_EXTRA:-2}
    docker exec mp$kind-dk cat /data/p1/d3/.minio.sys/buckets/.healing.bin > "$OUT/dk_$kind.tracker_at_kill.bin" 2>/dev/null
    kill9 mp$kind-dk dk_$kind; state $vol dk_$kind; export_vol $vol "$OUT/dk_$kind.tar"
    echo "$kind killed mid-heal: d3 objects $(count_objs $vol p1/d3) d2 objects $(count_objs $vol p1/d2)"
    load_tar "$OUT/dk_$kind.tar" s3lite-mp-dk-$other
    start $other mp$other-dk2 s3lite-mp-dk-$other || exit 1
    snap_tracker mp$other-dk2 dk_${kind}_resumed_by_$other 300
    manifest mp$other-dk2 dk_${kind}_resumed_by_$other; stop mp$other-dk2 dk_${kind}_resumed_by_$other; state s3lite-mp-dk-$other dk_${kind}_resumed_by_$other
    echo "after resume by $other: d3 objects $(count_objs s3lite-mp-dk-$other p1/d3) d2 objects $(count_objs s3lite-mp-dk-$other p1/d2)"
  done
  echo "--- killed trackers (Go-written vs Rust-written)"
  for kind in go rust; do py mp_unpack.py tracker "$CHK/dk_$kind.tracker_at_kill.bin" "$CHK/dk_$kind.tracker_at_kill.json" 2>&1 | tail -1; done
  cmp_json dk_go.tracker_at_kill.json dk_rust.tracker_at_kill.json dk_tracker 40
  echo "--- Rust resumes Go's kill / Go resumes Rust's kill: data vs original"
  cmp_json gen_go.manifest.json dk_go_resumed_by_rust.manifest.json dk_rust_resumes 10; cmp_json gen_go.manifest.json dk_rust_resumed_by_go.manifest.json dk_go_resumes 10
  rmvols s3lite-mp-dk-go s3lite-mp-dk-rust ;;
e-gen)
  # single pool Go volume (smaller data set) for the expansion scenario
  vol=s3lite-mp-egen; docker volume rm -f $vol >/dev/null 2>&1; docker volume create $vol >/dev/null
  start go mpgo-egen $vol "$POOL1" || exit 1
  MP_SCALE=${MP_SCALE:-4} py mp_gen.py https://mpgo-egen:9000 2>&1 | tail -2
  manifest mpgo-egen e_single; stop mpgo-egen e_single
  export_vol $vol "$OUT/e_single.tar"; state $vol e_single; rmvols $vol; ls -la "$OUT/e_single.tar" ;;
e)
  # add a second pool to an existing single pool Go volume: Go and Rust on /data/p1 + (new, empty) /data/p2, then cross start
  for kind in go rust; do
    vol=s3lite-mp-e-$kind; load_tar "$OUT/e_single.tar" $vol
    start $kind mp$kind-e $vol || exit 1
    manifest mp$kind-e e_$kind
    adm mp$kind-e pools | sed '1s/^HTTP [0-9]* //' > "$OUT/e_$kind.pools.json"
    py mp_put.py https://mp$kind-e:9000 exp-$kind 40 | tee "$OUT/e_$kind.put.txt"
    manifest mp$kind-e e_${kind}_after
    stop mp$kind-e e_$kind; state $vol e_$kind
    echo "$kind: objects p1 $(count_objs $vol p1) p2 $(count_objs $vol p2)"
  done
  echo "--- data seen right after expansion: Go vs Rust vs the single pool run"
  cmp_json e_single.manifest.json e_go.manifest.json e_go_vs_single 10; cmp_json e_single.manifest.json e_rust.manifest.json e_rust_vs_single 10
  echo "--- pools list"; cmp_json e_go.pools.json e_rust.pools.json e_pools 10
  echo "--- state: Go-expanded vs Rust-expanded (pool.bin 2 pools, format.json of the new pool, tree)"; cmp_json e_go.state.json e_rust.state.json e_state 40
  echo "== cross: Go on the Rust-expanded drives, Rust on the Go-expanded drives"
  export_vol s3lite-mp-e-rust "$OUT/e_rust.tar"; export_vol s3lite-mp-e-go "$OUT/e_go.tar"
  load_tar "$OUT/e_rust.tar" s3lite-mp-e-gor; start go mpgo-e2 s3lite-mp-e-gor || exit 1
  manifest mpgo-e2 e_gor; py mp_put.py https://mpgo-e2:9000 exp-gor 10 | tail -1; stop mpgo-e2 e_gor
  load_tar "$OUT/e_go.tar" s3lite-mp-e-rog; start rust mprust-e2 s3lite-mp-e-rog || exit 1
  manifest mprust-e2 e_rog; py mp_put.py https://mprust-e2:9000 exp-rog 10 | tail -1; stop mprust-e2 e_rog
  cmp_json e_rust_after.manifest.json e_gor.manifest.json e_gor 10; cmp_json e_go_after.manifest.json e_rog.manifest.json e_rog 10
  rmvols s3lite-mp-e-go s3lite-mp-e-rust s3lite-mp-e-gor s3lite-mp-e-rog ;;
heal)
  # deep recursive heal (dry run, then real) over both pools: items and drive states, Go vs Rust
  for kind in go rust; do
    vol=s3lite-mp-h-$kind; load_tar "$OUT/gen.tar" $vol
    start $kind mp$kind-h $vol || exit 1
    py mp_heal.py https://mp$kind-h:9000 $CHK/h_$kind.heal.json ${HEAL_TIMEOUT:-900}
    manifest mp$kind-h h_$kind; stop mp$kind-h h_$kind; rmvols $vol
  done
  echo "--- heal items Go vs Rust"; cmp_json h_go.heal.json h_rust.heal.json h_heal 40
  cmp_json gen_go.manifest.json h_rust.manifest.json h_rust_vs_gen 10 ;;
fn) "$@" ;;   # debugging: call one of the functions above, e.g. fn start rust name vol
b-rust)
  # decommission pool 1 performed by Rust from a clean state, then Go on the result
  vol=s3lite-mp-br; load_tar "$OUT/gen.tar" $vol
  start rust mprust-br $vol || exit 1
  adm mprust-br decom "$POOL1"
  status_wait mprust-br "$POOL1" ${DECOM_WAIT:-900} "$OUT/br_rust.status_final.json" || echo "!! decommission did not finish"
  tr -d '[:space:]' < "$OUT/br_rust.status_final.json" | cut -c1-400; echo
  manifest mprust-br br_rust; stop mprust-br br_rust; state $vol br_rust; export_vol $vol "$OUT/br_rust.tar"
  echo "objects left in pool 1: $(count_objs $vol p1) / pool 2: $(count_objs $vol p2)"
  echo "--- Rust after decommission vs original"; cmp_json gen_go.manifest.json br_rust.manifest.json br_rust_vs_gen 15
  load_tar "$OUT/br_rust.tar" s3lite-mp-br-gor
  start go mpgo-br2 s3lite-mp-br-gor || exit 1
  status_json mpgo-br2 "$POOL1" > "$OUT/br_gor.status.json"; manifest mpgo-br2 br_gor; stop mpgo-br2 br_gor
  echo "--- Go on Rust-decommissioned"; cmp_json br_rust.status_final.json br_gor.status.json br_gor_status 10; cmp_json gen_go.manifest.json br_gor.manifest.json br_gor 15
  rmvols s3lite-mp-br s3lite-mp-br-gor ;;
*) sed -n 2,16p "$0"; exit 2 ;;
esac
