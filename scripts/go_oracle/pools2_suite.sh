#!/usr/bin/env bash
# DOS-83 round 2: pool 2 decommission, multi-set pools, pool order, MRF replay, d-kill, rebalance started by Rust.
# Go reference (.check/go_bin/silo-go) vs the Rust port on identical drives; helpers come from multipool_suite.sh (lib mode).
# Usage: pools2_suite.sh <mode> [args]       results in .check/pools2 (OUT), data volumes s3lite-p2-*, containers p2*-*
#   gen                          Go, 2 pools x 1 set (gen.tar, MP_SCALE=3 data set)
#   ms-gen                       Go, 2 pools x 2 sets of 4 drives (ms.tar)
#   decom <kind> <label> <pool|1|2> [tar]   full decommission of pool 1 or 2 by <kind>, rollback check with Go
#   decom-kill <kind> <label> <1|2>         decommission killed half way (state in <label>.tar)
#   resume <kind> <in-label> <1|2> <label>  <kind> resumes the killed state <in-label>.tar to completion
#   ms <kind> <label>            multi-set volume: read, decommission pool 1, writes, state, rollback
#   order <kind> <label>         pool removed / added / re-ordered on the command line
#   mrf <writer> <replayer> <label>  drive missed writes (MRF list.bin by <writer>), replayed by <replayer>
#   reb-kill <kind> <label>      rebalance started by <kind>, killed; reb-resume <kind> <in-label> <label>
#   decom-cancel <kind-cancel> <kind-restart> <label> <1|2>  decommission canceled half way, restart, writes, decommission again
#   cancel-ms <kind-cancel> <kind-restart> <label>  decommission of the 2 set pool 2 canceled, restarted by the other kind
#   reb-ms <kind-start> <kind-resume> <label>  rebalance on 2 pools x 2 sets: start, stop (admin API; RMS_KILL=1: SIGKILL), restart, start again, finish
#   cmp <labelA> <labelB>        diff of the results of two labels (state, status, pools, manifest)
export OUT="${OUT:-.check/pools2}"
export TARGET_VOL="${TARGET_VOL:-silo-target-pools2}"
export MPX="${MPX:--e MP_STATE_META=1}"
# the scanner (speed fastest) rewrites .usage-cache.bin of a pool being decommissioned (it saves through its own set); with a 15 s cycle a slow
# walk never sees an empty pool (same on Go, only faster), so the suite uses a realistic cycle
export SCANNER_CYCLE="${SCANNER_CYCLE:-1h}"; export SCANNER_SPEED="${SCANNER_SPEED:-default}"  # "fastest" never idles
MODE2="${1:-}"; shift || true
cd "${MP_ROOT:-$(dirname "$0")/../..}"
# shellcheck disable=SC1091
. scripts/go_oracle/multipool_suite.sh lib
set +e
D8A='/data/p1/d{1...8}'; D8B='/data/p2/d{1...8}'; P3='/data/p3/d{1...4}'
pool_arg() { case "$1" in 1) echo "$POOL1" ;; 2) echo "$POOL2" ;; *) echo "$1" ;; esac; }
cn_of() { echo "p2$1-${2//_/-}"; }
pools_json() { adm "$1" pools | sed '1s/^HTTP [0-9]* //' > "$OUT/$2.pools.json"; }
settle() { # settle <cn> <label>: wait for the first scanner cycle (it saves .usage-cache.bin into every pool all the time)
  usage_wait "$1" "$2.usage" || echo "!! no usage snapshot"; sleep ${SETTLE:-8}
}
fin() { # fin <cn> <vol> <label>: manifest, stop, state, tar
  manifest "$1" "$3"; stop "$1" "$3"; state "$2" "$3"; export_vol "$2" "$OUT/$3.tar"
}
rollback() { # rollback <label> <ref-manifest> [server args...]: Go on the drives left by the label's run
  local label="$1" ref="$2"; shift 2
  local vol=s3lite-p2-$label-gor
  load_tar "$OUT/$label.tar" $vol
  start go "$(cn_of go ${label}_gor)" $vol "$@" || { echo "!! rollback: Go did not start"; return 1; }
  local cn; cn=$(cn_of go ${label}_gor)
  pools_json "$cn" ${label}_gor; manifest "$cn" ${label}_gor; stop "$cn" ${label}_gor
  echo "--- rollback $label: Go on the Rust/Go-touched drives vs $ref"
  cmp_json "$ref" ${label}_gor.manifest.json ${label}_rollback 10
  rmvols $vol
}
decom() {
  local kind="$1" label="$2" pool; pool=$(pool_arg "$3"); local tar="${4:-$OUT/gen.tar}"
  local vol=s3lite-p2-$label cn; cn=$(cn_of "$kind" "$label")
  load_tar "$tar" $vol; start "$kind" "$cn" $vol || return 1
  pools_json "$cn" ${label}_before; settle "$cn" "$label"
  adm "$cn" decom "$pool" | tee "$OUT/$label.decom_start.txt"
  status_wait "$cn" "$pool" ${DECOM_WAIT:-900} "$OUT/$label.status_final.json" || echo "!! decommission did not finish"
  tr -d '[:space:]' < "$OUT/$label.status_final.json" | cut -c1-400; echo
  pools_json "$cn" "$label"; fin "$cn" $vol "$label"
  echo "objects left: p1 $(count_objs $vol p1) p2 $(count_objs $vol p2)"
  grep -c panicked "$OUT/$label.server.log" | sed 's/^/panics: /'
  rmvols $vol
  echo "--- $label vs original data"; cmp_json gen_go.manifest.json "$label.manifest.json" ${label}_vs_gen 10
  rollback "$label" gen_go.manifest.json
}
decom_kill() {
  local kind="$1" label="$2" pool; pool=$(pool_arg "$3")
  local vol=s3lite-p2-$label cn t0 st; cn=$(cn_of "$kind" "$label")
  load_tar "$OUT/gen.tar" $vol; start "$kind" "$cn" $vol || return 1
  adm "$cn" decom "$pool" | tee "$OUT/$label.decom_start.txt"
  t0=$SECONDS
  while ((SECONDS - t0 < ${KILL_AFTER:-25})); do
    sleep 3; st=$(status_json "$cn" "$pool" 2>&1); echo "  [$((SECONDS - t0))s] $(echo "$st" | tr -d '[:space:]' | cut -c1-200)"
    echo "$st" | grep -q '"complete": *true' && { echo "!! completed before the kill"; break; }
  done
  status_json "$cn" "$pool" > "$OUT/$label.status_at_kill.json" 2>&1
  kill9 "$cn" "$label"; state $vol "$label"; export_vol $vol "$OUT/$label.tar"
  echo "objects left: p1 $(count_objs $vol p1) p2 $(count_objs $vol p2)"; rmvols $vol
}
resume() {
  local kind="$1" in="$2" pool; pool=$(pool_arg "$3"); local label="$4"
  local vol=s3lite-p2-$label cn; cn=$(cn_of "$kind" "$label")
  load_tar "$OUT/$in.tar" $vol; start "$kind" "$cn" $vol || return 1
  status_json "$cn" "$pool" > "$OUT/$label.status_start.json"; pools_json "$cn" ${label}_start
  status_wait "$cn" "$pool" ${DECOM_WAIT:-1500} "$OUT/$label.status_final.json" || echo "!! did not finish"
  tr -d '[:space:]' < "$OUT/$label.status_final.json" | cut -c1-400; echo
  fin "$cn" $vol "$label"; echo "objects left: p1 $(count_objs $vol p1) p2 $(count_objs $vol p2)"; rmvols $vol
  echo "--- $label vs original data"; cmp_json gen_go.manifest.json "$label.manifest.json" ${label}_vs_gen 10
  rollback "$label" gen_go.manifest.json
}
mrf() { # mrf <writer> <replayer> <label>
  local w="$1" r="$2" label="$3" vol=s3lite-p2-$3 cw cr; cw=$(cn_of "$w" "${label}_w"); cr=$(cn_of "$r" "${label}_r")
  load_tar "$OUT/gen.tar" $vol; start "$w" "$cw" $vol || return 1
  docker exec "$cw" sh -c 'mv /data/p1/d3 /data/p1/d3.off && touch /data/p1/d3'; sleep 3  # a file in place of the drive: it stays offline
  py mp_over.py "https://$cw:9000" ${MRF_N:-400} | tee "$OUT/$label.over.txt"
  [ -n "${MRF_MIX:-}" ] && py mp_mrfmix.py "https://$cw:9000" | tee -a "$OUT/$label.over.txt"
  stop "$cw" "${label}_w"
  docker run --rm -v $vol:/data alpine sh -c 'f=$(find /data -name list.bin | head -1); echo "list.bin: $f"; [ -n "$f" ] && cat "$f"' > "$OUT/$label.list.raw"
  head -c 120 "$OUT/$label.list.raw" | head -1; tail -n +2 "$OUT/$label.list.raw" > "$OUT/$label.list.bin"
  [ -s "$OUT/$label.list.bin" ] && py mp_unpack.py mrf "$CHK/$label.list.bin" "$CHK/$label.list.json" | tail -1
  [ -n "${MRF_WRITER_ONLY:-}" ] && { rmvols $vol; return 0; }
  docker run --rm -v $vol:/data alpine sh -c 'rm -f /data/p1/d3 && mv /data/p1/d3.off /data/p1/d3'
  [ -n "${MRF_DROP:-}" ] && docker run --rm -v $vol:/data alpine sh -c 'find /data -name list.bin -delete'
  export_vol $vol "$OUT/${label}_w.tar"; rmvols $vol
  load_tar "$OUT/${label}_w.tar" $vol; start "$r" "$cr" $vol || return 1
  local i; for ((i = 0; i < ${MRF_WAIT:-240}; i += 6)); do
    sleep 6; MPX= pyvol $vol mp_stale.py /data p1/d2 p1/d3 | head -1 | tee "$OUT/$label.stale.txt"
    grep -q 'stale 0 ' "$OUT/$label.stale.txt" && break
  done
  [ -n "${MRF_MIX:-}" ] && docker run --rm -v $vol:/data alpine sh -c 'for p in p1 p2; do for d in d3 d1; do echo "$p/$d: $(ls -d /data/$p/$d/mrfb 2>&1)"; done; done' | tee "$OUT/$label.bucket.txt"
  MPX="-e MP_STATE_META=1 -e MP_STATE_NOMTIME=1" fin "$cr" $vol "${label}_r"; rmvols $vol
  grep -c panicked "$OUT/${label}_w.server.log" "$OUT/${label}_r.server.log"
}
ms() { # ms <kind> <label>: 2 pools x 2 sets: drives of the second set of pool 1 and of the first set of pool 2 replaced, heal, writes
  # (a decommission of such a pool never ends on Go: the scanner saves .usage-cache.bin into the set it scans, the pool level delete
  # looks in the hashed set, so the walk finds the same entries again and again; Rust does the same, see multipool notes)
  local kind="$1" label="$2" vol=s3lite-p2-$2 cn; cn=$(cn_of "$kind" "$2")
  export EXTRA_ENV="-e MINIO_ERASURE_SET_DRIVE_COUNT=4"
  load_tar "$OUT/ms_gen.tar" $vol
  docker run --rm -v $vol:/data alpine sh -c 'for d in p1/d6 p2/d2; do rm -rf /data/$d/* /data/$d/.[!.]*; done'
  start "$kind" "$cn" $vol "$D8A" "$D8B" || return 1
  local i; for ((i = 0; i < ${MS_WAIT:-300}; i += 6)); do
    sleep 6; { MPX= pyvol $vol mp_stale.py /data p1/d5 p1/d6 | head -1; MPX= pyvol $vol mp_stale.py /data p2/d1 p2/d2 | head -1; } > "$OUT/$label.stale.txt"
    [ "$(grep -c 'stale 0 ' "$OUT/$label.stale.txt")" = 2 ] && break
  done
  cat "$OUT/$label.stale.txt"; sleep 12   # the tracker is written at the end
  manifest "$cn" "${label}_read"; pools_json "$cn" "$label"
  py mp_over.py "https://$cn:9000" 200 | tee "$OUT/$label.over.txt"
  fin "$cn" $vol "$label"; rmvols $vol
  echo "--- $label read after the heal vs generated data"; cmp_json ms_gen.manifest.json "${label}_read.manifest.json" ${label}_vs_gen 10
  rollback "$label" "$label.manifest.json" "$D8A" "$D8B"
}
ms_place() { # ms_place <kind> <label>: one pool of 2 sets formatted by Go (ms1.tar); <kind> writes the same objects, set placement compared
  local kind="$1" label="$2" vol=s3lite-p2-$2 cn; cn=$(cn_of "$kind" "$2")
  export EXTRA_ENV="-e MINIO_ERASURE_SET_DRIVE_COUNT=4"
  load_tar "$OUT/ms1.tar" $vol; start "$kind" "$cn" $vol "$D8A" || return 1
  py mp_put.py "https://$cn:9000" exp 120 | tee "$OUT/$label.put.txt"
  fin "$cn" $vol "$label"; rmvols $vol
  rollback "$label" "$label.manifest.json" "$D8A"
}
ostep() { # ostep <kind> <label> <in-label|tar path> <args...>: start <kind> on the drives of the input with the given command line
  local kind="$1" label="$2" in="$3"; shift 3
  local vol=s3lite-p2-$label cn; cn=$(cn_of "$kind" "$label")
  load_tar "$in" $vol; start "$kind" "$cn" $vol "$@" || { docker logs --tail 5 "$cn" 2>&1 | cut -c1-300; return 1; }
  pools_json "$cn" "$label"
  fin "$cn" $vol "$label"; rmvols $vol
}
order() { # order <kind> <label> <tar of a volume with pool 1 decommissioned>
  local kind="$1" label="$2" tar="$3" p3="$P3"
  ostep "$kind" "${label}_a" "$tar" "$POOL1" "$POOL2"                     # unchanged command line, pool 1 is decommissioned
  ostep "$kind" "${label}_b" "$OUT/${label}_a.tar" "$POOL2"              # pool 1 removed from the command line
  ostep "$kind" "${label}_c" "$OUT/${label}_b.tar" "$POOL2" "$p3"        # new pool appended
  ostep "$kind" "${label}_d" "$OUT/${label}_c.tar" "$p3" "$POOL2"        # order swapped
  ostep "$kind" "${label}_e" "$OUT/${label}_d.tar" "$POOL2" "$p3"        # and back
  rollback "${label}_e" "${label}_e.manifest.json" "$POOL2" "$p3"
}
swap() { # swap <kind> <label>: pool order changed on a volume that has no decommission at all
  ostep "$1" "$2" "$OUT/gen.tar" "$POOL2" "$POOL1"
  rollback "$2" gen_go.manifest.json "$POOL2" "$POOL1"
}
reb_kill() { # reb_kill <kind> <label>: rebalance started by <kind> (pool 1 on a small loop image), SIGKILL after $REBAL_RUN s
  local kind="$1" label="$2" vol=s3lite-p2-$2 cn; cn=$(cn_of "$kind" "$2")
  export LOOP=1; load_tar "$OUT/gen.tar" $vol; start "$kind" "$cn" $vol || return 1
  adm "$cn" rebal-start | tee "$OUT/$label.rebal_start.txt"; sleep ${REBAL_RUN:-20}
  adm "$cn" rebal-status | sed '1s/^HTTP [0-9]* //' > "$OUT/$label.status_at_kill.json"; tr -d '[:space:]' < "$OUT/$label.status_at_kill.json" | cut -c1-500; echo
  kill9 "$cn" "$label"; export_vol $vol "$OUT/$label.tar"; state $vol "$label"
  echo "objects: p1 $(count_objs $vol p1) p2 $(count_objs $vol p2)"; rmvols $vol; unset LOOP
}
reb_resume() { # reb_resume <kind> <in-label> <label>: <kind> continues the rebalance left in <in-label>.tar
  local kind="$1" in="$2" label="$3" vol=s3lite-p2-$3 cn; cn=$(cn_of "$kind" "$3")
  export LOOP=1; load_tar "$OUT/$in.tar" $vol; start "$kind" "$cn" $vol || return 1
  adm "$cn" rebal-status | sed '1s/^HTTP [0-9]* //' > "$OUT/$label.status_start.json"
  rebal_wait "$cn" ${REBAL_WAIT:-900} "$OUT/$label.status_final.json" || echo "!! $kind rebalance did not finish"
  tr -d '[:space:]' < "$OUT/$label.status_final.json" | cut -c1-500; echo
  manifest "$cn" "$label"; stop "$cn" "$label"; state $vol "$label"; export_vol $vol "$OUT/$label.tar"
  echo "objects: p1 $(count_objs $vol p1) p2 $(count_objs $vol p2)"; rmvols $vol; unset LOOP
  export LOOP=1; rollback "$label" gen_go.manifest.json; unset LOOP
}
cancel_a() { # cancel_a <kind> <label> <pool>: decommission started, canceled after $CANCEL_AFTER s, clean stop (state in <label>.tar)
  local kind="$1" label="$2" pool="$3" vol=s3lite-p2-$2 cn; cn=$(cn_of "$kind" "$2")
  load_tar "$OUT/gen.tar" $vol; start "$kind" "$cn" $vol || return 1
  adm "$cn" decom "$pool" | tee "$OUT/$label.decom_start.txt"; sleep ${CANCEL_AFTER:-8}
  status_json "$cn" "$pool" > "$OUT/$label.status_before_cancel.json"
  adm "$cn" cancel "$pool" | tee "$OUT/$label.cancel.txt"; sleep 4
  status_json "$cn" "$pool" > "$OUT/$label.status_canceled.json"; tr -d '[:space:]' < "$OUT/$label.status_canceled.json" | cut -c1-300; echo
  adm "$cn" cancel "$pool" | tee "$OUT/$label.cancel2.txt"   # second cancel: same answer on both sides
  pools_json "$cn" "$label"; fin "$cn" $vol "$label"
  echo "objects left: p1 $(count_objs $vol p1) p2 $(count_objs $vol p2)"; rmvols $vol
  echo "--- $label vs original data"; cmp_json gen_go.manifest.json "$label.manifest.json" ${label}_vs_gen 10
}
cancel_b() { # cancel_b <kind> <in-label> <label> <pool>: restart on the canceled state: no resume, writes, pool still readable
  local kind="$1" in="$2" label="$3" pool="$4" vol=s3lite-p2-$3 cn; cn=$(cn_of "$kind" "$3")
  load_tar "$OUT/$in.tar" $vol; start "$kind" "$cn" $vol || return 1
  status_json "$cn" "$pool" > "$OUT/$label.status_start.json"; pools_json "$cn" ${label}_start; sleep ${CANCEL_IDLE:-20}
  status_json "$cn" "$pool" > "$OUT/$label.status_idle.json"; tr -d '[:space:]' < "$OUT/$label.status_idle.json" | cut -c1-300; echo
  manifest "$cn" ${label}_pre; py mp_put.py "https://$cn:9000" cancel 120 | tee "$OUT/$label.put.txt"
  fin "$cn" $vol "$label"; echo "objects: p1 $(count_objs $vol p1) p2 $(count_objs $vol p2)"; rmvols $vol
  echo "--- $label (before the writes) vs original data"; cmp_json gen_go.manifest.json "${label}_pre.manifest.json" ${label}_vs_gen 10
  rollback "$label" "$label.manifest.json"
}
cancel_c() { # cancel_c <kind> <in-label> <label> <pool>: decommission started again after the cancel, runs to completion
  local kind="$1" in="$2" label="$3" pool; pool=$(pool_arg "$4"); local vol=s3lite-p2-$3 cn; cn=$(cn_of "$kind" "$3")
  load_tar "$OUT/$in.tar" $vol; start "$kind" "$cn" $vol || return 1
  adm "$cn" decom "$pool" | tee "$OUT/$label.decom_start.txt"
  status_wait "$cn" "$pool" ${DECOM_WAIT:-900} "$OUT/$label.status_final.json" || echo "!! decommission did not finish"
  tr -d '[:space:]' < "$OUT/$label.status_final.json" | cut -c1-300; echo
  pools_json "$cn" "$label"; fin "$cn" $vol "$label"
  echo "objects left: p1 $(count_objs $vol p1) p2 $(count_objs $vol p2)"; rmvols $vol
  echo "--- $label vs the data before the decommission"; cmp_json "$in.manifest.json" "$label.manifest.json" ${label}_vs_in 10
  rollback "$label" "$in.manifest.json"
}
decom_cancel() { # decom_cancel <kind-cancel> <kind-restart> <label> <1|2>: all of cancel_a, cancel_b, cancel_c
  local k1="$1" k2="$2" label="$3" pool; pool=$(pool_arg "$4")
  cancel_a "$k1" "${label}_a" "$pool" && cancel_b "$k2" "${label}_a" "${label}_b" "$pool" && cancel_c "$k2" "${label}_b" "${label}_c" "$4"
}
cancel_ms() { # cancel_ms <kind-cancel> <kind-restart> <label>: pool 2 (2 sets) decommission canceled; restarted by the other kind
  local k1="$1" k2="$2" label="$3" vol=s3lite-p2-$3 cn; cn=$(cn_of "$k1" "${3}_a")
  export EXTRA_ENV="-e MINIO_ERASURE_SET_DRIVE_COUNT=4"
  load_tar "$OUT/ms_gen.tar" $vol; start "$k1" "$cn" $vol "$D8A" "$D8B" || return 1
  adm "$cn" decom "$D8B" | tee "$OUT/${label}_a.decom_start.txt"; sleep ${CANCEL_AFTER:-8}
  adm "$cn" cancel "$D8B" | tee "$OUT/${label}_a.cancel.txt"; sleep 4
  status_json "$cn" "$D8B" > "$OUT/${label}_a.status_canceled.json"; tr -d '[:space:]' < "$OUT/${label}_a.status_canceled.json" | cut -c1-300; echo
  fin "$cn" $vol "${label}_a"; rmvols $vol
  echo "--- ${label}_a vs original data"; cmp_json ms_gen.manifest.json "${label}_a.manifest.json" ${label}_a_vs_gen 10
  vol=s3lite-p2-${label}_b; cn=$(cn_of "$k2" "${label}_b")
  load_tar "$OUT/${label}_a.tar" $vol; start "$k2" "$cn" $vol "$D8A" "$D8B" || return 1
  status_json "$cn" "$D8B" > "$OUT/${label}_b.status_start.json"; sleep ${CANCEL_IDLE:-20}
  status_json "$cn" "$D8B" > "$OUT/${label}_b.status_idle.json"; tr -d '[:space:]' < "$OUT/${label}_b.status_idle.json" | cut -c1-300; echo
  fin "$cn" $vol "${label}_b"; rmvols $vol
  rollback "${label}_b" "${label}_b.manifest.json" "$D8A" "$D8B"; unset EXTRA_ENV
}
reb_ms_a() { # reb_ms_a <kind> <label>: 2 pools x 2 sets (pool 1 on a size limited loop image), rebalance started, stopped by the admin API
  local kind="$1" label="$2" vol=s3lite-p2-$2 cn; cn=$(cn_of "$kind" "$2")
  export LOOP=1 EXTRA_ENV="-e MINIO_ERASURE_SET_DRIVE_COUNT=4"; load_tar "$OUT/ms_gen.tar" $vol
  start "$kind" "$cn" $vol "$D8A" "$D8B" || { unset LOOP; return 1; }
  adm "$cn" rebal-status | sed '1s/^HTTP [0-9]* //' > "$OUT/$label.status_loaded.json"
  adm "$cn" rebal-start | tee "$OUT/$label.rebal_start.txt"; sleep ${REBAL_RUN:-15}
  adm "$cn" rebal-status | sed '1s/^HTTP [0-9]* //' > "$OUT/$label.status_running.json"
  if [ -n "${RMS_KILL:-}" ]; then kill9 "$cn" "$label"   # SIGKILL: the next start continues the rebalance by itself
  else
    adm "$cn" rebal-stop | tee "$OUT/$label.rebal_stop.txt"; sleep 5
    adm "$cn" rebal-status | sed '1s/^HTTP [0-9]* //' > "$OUT/$label.status_stopped.json"; tr -d '[:space:]' < "$OUT/$label.status_stopped.json" | cut -c1-400; echo
    manifest "$cn" "$label"; stop "$cn" "$label"
  fi
  state $vol "$label"; export_vol $vol "$OUT/$label.tar"
  echo "objects: p1 $(count_objs $vol p1) p2 $(count_objs $vol p2)"; rmvols $vol; unset LOOP EXTRA_ENV
}
reb_ms_b() { # reb_ms_b <kind> <in-label> <label>: <kind> restarts on the stopped state, rebalance started again and run to completion
  local kind="$1" in="$2" label="$3" vol=s3lite-p2-$3 cn; cn=$(cn_of "$kind" "$3")
  export LOOP=1 EXTRA_ENV="-e MINIO_ERASURE_SET_DRIVE_COUNT=4"; load_tar "$OUT/$in.tar" $vol
  start "$kind" "$cn" $vol "$D8A" "$D8B" || { unset LOOP; return 1; }
  adm "$cn" rebal-status | sed '1s/^HTTP [0-9]* //' > "$OUT/$label.status_loaded.json"; sleep 5
  adm "$cn" rebal-status | sed '1s/^HTTP [0-9]* //' > "$OUT/$label.status_idle.json"
  [ -z "${RMS_KILL:-}" ] && adm "$cn" rebal-start | tee "$OUT/$label.rebal_start.txt"
  rebal_wait "$cn" ${REBAL_WAIT:-900} "$OUT/$label.status_final.json" || echo "!! $kind rebalance did not finish"
  tr -d '[:space:]' < "$OUT/$label.status_final.json" | cut -c1-400; echo
  manifest "$cn" "$label"; stop "$cn" "$label"; state $vol "$label"; export_vol $vol "$OUT/$label.tar"
  echo "objects: p1 $(count_objs $vol p1) p2 $(count_objs $vol p2)"; rmvols $vol
  rollback "$label" ms_gen.manifest.json "$D8A" "$D8B"; unset LOOP EXTRA_ENV
}
reb_ms() { # reb_ms <kind-start> <kind-resume> <label>
  reb_ms_a "$1" "${3}_a" && reb_ms_b "$2" "${3}_a" "${3}_b"
}
case "$MODE2" in
gen) MP_SCALE=${MP_SCALE:-3} bash scripts/go_oracle/multipool_suite.sh gen ;;
ms-gen)
  vol=s3lite-p2-msgen; docker volume rm -f $vol >/dev/null 2>&1; docker volume create $vol >/dev/null
  export EXTRA_ENV="-e MINIO_ERASURE_SET_DRIVE_COUNT=4"
  start go p2go-msgen $vol "$D8A" "$D8B" || exit 1
  MP_SCALE=${MP_SCALE:-3} py mp_gen.py https://p2go-msgen:9000 2>&1 | tail -2
  fin p2go-msgen $vol ms_gen; rmvols $vol; ls -la "$OUT/ms_gen.tar" ;;
ms-empty)
  vol=s3lite-p2-ms1; docker volume rm -f $vol >/dev/null 2>&1; docker volume create $vol >/dev/null
  export EXTRA_ENV="-e MINIO_ERASURE_SET_DRIVE_COUNT=4"
  start go p2go-ms1 $vol "$D8A" || exit 1
  py mp_mkb.py https://p2go-ms1:9000 plain
  fin p2go-ms1 $vol ms1; rmvols $vol ;;
ms-place) ms_place "$@" ;;
decom) decom "$@" ;;
decom-kill) decom_kill "$@" ;;
resume) resume "$@" ;;
mrf) mrf "$@" ;;
ms) ms "$@" ;;
order) order "$@" ;;
swap) swap "$@" ;;
reb-kill) reb_kill "$@" ;;
reb-resume) reb_resume "$@" ;;
decom-cancel) decom_cancel "$@" ;;
reb-ms) reb_ms "$@" ;;
cancel-ms) cancel_ms "$@" ;;
cmp) cmp_json "$1.state.json" "$2.state.json" "cmp_$1_$2_state" "${3:-60}" ;;
fn) "$@" ;;
*) sed -n 2,17p "$0"; exit 2 ;;
esac
