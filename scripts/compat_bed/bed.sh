#!/usr/bin/env bash
# The turns of the compatibility bed. For every drive layout and for each server as the first writer:
#
#   1 first writes the data set            (control: first restarts on a copy of its own drives, which gives the noise floor)
#   2 second takes the drives over, reads  (erasure: also on a copy with two drives' objects gone, so parity must decode)
#   3 second writes on top
#   4 first takes the drives back, reads, writes on top
#   5 second reads once more
#
# Every read is compared with what the last writer itself showed. Findings go to $BED_OUT, one directory a case.
#
#   bed.sh                          every layout of BED_LAYOUTS in every order of BED_FIRST
#   bed.sh case <layout> <first>    the turns of one order (a process of its own, so that a failure ends that case only)
#   bed.sh site <layout> <first>    site replication of one order
BED_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source-path=SCRIPTDIR
for part in strict client server payload admin data observe sites; do . "$BED_DIR/$part.sh"; done

OUT=${BED_OUT:-/out}
DRIVES_ROOT=${DRIVES_ROOT:-/drives}
BED_READER=${BED_READER:-/reader/bed-reader}
PAYLOADS=${PAYLOADS:-/tmp/payloads}
OURS_ADMIN=${OURS_ADMIN:-rest}
declare -A LAYOUT_DRIVES=([single]=1 [erasure]=4 [nokms]=1) LAYOUT_KMS=([single]=1 [erasure]=1 [nokms]=0)

other_of() { if [ "$1" = original ]; then echo ours; else echo original; fi; }
# with BED_SELF=1 the server under test plays both sides
env_of() { if [ "${BED_SELF:-0}" = 1 ]; then echo ours; else echo "$1"; fi; }
binary_of() {
  local kind
  kind=$(env_of "$1")
  if [ "$kind" = ours ]; then echo "$OURS_BIN"; else echo "$ORIGINAL_BIN"; fi
}
# admin_of <kind>: rest, client or none
admin_of() {
  local mode=client kind
  kind=$(env_of "$1")
  [ "$kind" != ours ] || mode=$OURS_ADMIN
  if [ "$mode" = client ] && [ -z "${ADMIN_CLIENT:-}" ]; then mode=none; fi
  echo "$mode"
}
kms_key() { if [ "$KMS" = 1 ]; then echo "$KMS_KEY"; else echo -; fi; }

# empty <directory>: without its content, and without it
empty() { [ ! -e "$1" ] || find "$1" -depth -delete; }

# note <key> <JSON value>: a step of the report of the case
note() { jq -cn --arg key "$1" --argjson value "$2" '{$key, $value}' >>"$DIR/notes"; }
fail() {
  echo "$1" >>"$DIR/failures"
  echo "  FAILED: $1"
}

# repair <kind> <label> <drive>...: a configuration the original cannot parse keeps its IAM unloaded and hides every later
# check: report it as the finding it is, reset that one subsystem with the admin client, restart (BED_REPAIR=0 leaves the
# state as found)
repair() {
  local kind=$1 label=$2 bad shown subsystems subsystem said code result='{}'
  shift 2
  sleep 4
  bad=$(awk 'index($0, "found invalid keys")' "$SERVER_LOG" | LC_ALL=C sort -u)
  [ -n "$bad" ] || return 0
  shown=$(head -n 5 <<<"$bad" | jq -cR '.[0:400]' | jq -cs .)
  note "$label: $kind cannot load the stored configuration" "$shown"
  echo "  [$label] $kind cannot load the stored configuration"
  [ "${BED_REPAIR:-1}" = 1 ] || return 0
  client_alias s
  subsystems=$(sed -n "s/.*for '\([a-z_]*\)\(:[^']*\)\{0,1\}' sub-system.*/\1/p" <<<"$bad" | LC_ALL=C sort -u)
  for subsystem in $subsystems; do
    code=0
    said=$(client_run admin config reset s "$subsystem" 2>&1 >/dev/null) || code=$?
    [ "$code" != 0 ] || said=reset
    result=$(jq -c --arg key "$subsystem" --arg value "${said:0:200}" '.[$key] = $value' <<<"$result")
  done
  note "$label: repair applied" "$result"
  server_stop "$SERVER_PID"
  SERVER_LOG="$DIR/$label-$kind-repaired.log"
  server_start "$(env_of "$kind")" "$(binary_of "$kind")" 9000 "$KMS" "$SERVER_LOG" "$@"
  server_wait "$SERVER_PID" 9000 "$SERVER_LOG"
}

# start <kind> <label> <drive>...
start() {
  local kind=$1 label=$2 since=${EPOCHREALTIME/./}
  shift 2
  echo "  [$label] start $kind"
  SERVER_LOG="$DIR/$label-$kind.log"
  server_start "$(env_of "$kind")" "$(binary_of "$kind")" 9000 "$KMS" "$SERVER_LOG" "$@"
  server_wait "$SERVER_PID" 9000 "$SERVER_LOG"
  ENDPOINT=https://127.0.0.1:9000
  ADMIN_MODE=$(admin_of "$kind")
  [ "$ADMIN_MODE" != client ] || repair "$kind" "$label" "$@"
  [ "$ADMIN_MODE" != client ] || client_alias s
  took "$label start" "$since"
}

stop() {
  local label=$1 scanned step code=0 damaged listed since=${EPOCHREALTIME/./}
  server_stop "$SERVER_PID"
  took "$label stop" "$since"
  scanned=$(scan_log "$SERVER_LOG")
  step=$(jq -cn --arg exit "$STOP_CODE" --argjson scanned "$scanned" '{exit: ($exit | tonumber? // $exit)} + $scanned')
  note "$label/stop" "$step"
  [ -n "$PLANTED" ] || return 0
  damaged=$("$BED_DIR/drives.sh" damage "${DRIVES[@]}") || code=$?
  # 0: nothing is damaged; 1: what is damaged is listed
  [ "$code" = 0 ] || [ "$code:${damaged:+listed}" = 1:listed ]
  [ -n "$damaged" ] || return 0
  listed=$(jq -cR . <<<"$damaged" | jq -cs .)
  note "$label/planted records damaged" "$listed"
}

# look <kind> <label> [<expected look> <what it is>]
look() {
  local kind=$1 label=$2 expected=${3:-} against=${4:-} all bad differences refused with_admin=1 values
  sleep 2
  [ "$ADMIN_MODE" != none ] || with_admin=0
  TURN=$label
  observe "$DIR/$label.json" "$with_admin"
  values=$(jq '[paths(scalars)] | length' "$DIR/$label.json")
  echo "  [$label] observed $values values"
  [ -n "$expected" ] || return 0
  all=$(jq -cn -L "$BED_DIR" --slurpfile a "$expected" --slurpfile b "$DIR/$label.json" \
    'include "bed"; [differences($a[0]; $b[0]; "")]')
  note "$label: differences from $against" "$all"
  bad=$("$BED_DIR/judge.sh" look "$kind" "$label" "$expected" "$DIR/$label.json") || [ $? = 1 ]
  [ -n "$bad" ] # a judgement that says nothing is not a pass
  if [ "$bad" != '[]' ]; then
    jq -c --arg label "$label" '.[] | [$label] + .' <<<"$bad" >>"$DIR/unexpected"
    note "$label: UNEXPECTED differences" "$bad"
  fi
  differences=$(jq length <<<"$all")
  refused=$(jq length <<<"$bad")
  echo "  [$label] $differences differences from $against, $refused not accepted"
}

# write <kind> <label> <turn, or - for the data set>
write() {
  local kind=$1 label=$2 turn=$3 refused tier name said operations count since
  OPS="$DIR/ops-$label"
  TURN=$label
  : >"$OPS"
  since=${EPOCHREALTIME/./}
  if [ "$turn" = - ]; then write_initial; else modify "$turn"; fi
  took "$label write: data" "$since"
  since=${EPOCHREALTIME/./}
  if [ "$turn" = - ]; then
    [ "$ADMIN_MODE" = none ] || admin_initial
  else
    [ "$ADMIN_MODE" = none ] || admin_modify "$turn"
  fi
  took "$label write: admin" "$since"
  refused=$(jq -cR 'split("\t") | {key: .[0], value: (.[1:] | join(" "))}' "$OPS" |
    jq -cs 'from_entries | with_entries(select(.value != "ok"))')
  [ -s "$OPS" ] # a turn that did nothing has nothing to compare
  note "$label: operations refused by $kind" "$refused"
  tier=$(jq -r 'to_entries[] | select(.key | startswith("admin/tier")) | "\(.key)\t\(.value)"' <<<"$refused")
  if [ -n "$tier" ]; then
    while IFS=$'\t' read -r name said; do fail "$label: $name refused by $kind: $said"; done <<<"$tier"
  fi
  operations=$(cut -f1 "$OPS" | sort -u | wc -l)
  count=$(jq length <<<"$refused")
  echo "  [$label] $operations operations, $count refused"
}

# keep_records <label> <access key> <secret>: the tier configuration as the drives hold it: it has to name the account of
# the last add or edit
keep_records() {
  local label=$1 record="$DIR/record-$1.json" comparable problems listed problem sealed=false said key
  shift
  key=$(kms_key)
  if "$BED_READER" record config/tier-config.bin "$key" "${DRIVES[@]}" >"$record" 2>"$record.err"; then
    comparable=$(jq -c -L "$BED_DIR" 'include "bed"; comparable' "$record")
    [ "$KMS" != 1 ] || sealed=true
    problems=$("$BED_DIR/judge.sh" tier "$record" "$sealed" "$@") || [ $? = 1 ]
  else
    comparable=null
    said=$(head -c 300 "$record.err")
    problems=$(jq -cn --arg said "config/tier-config.bin cannot be read: $said" '[$said]')
  fi
  [ -n "$problems" ]
  echo "  [$label] stored tier configuration: $comparable"
  echo "$comparable" >"$DIR/records-$label.json"
  jq -cn --arg key "$label" --argjson value "$comparable" '{$key, $value}' >>"$DIR/records"
  listed=$(jq -r '.[]' <<<"$problems")
  if [ -n "$listed" ]; then
    while IFS= read -r problem; do fail "$label: $problem"; done <<<"$listed"
  fi
}

# the helper holds the bucket of the tier and the target of replication
start_helper() {
  local t access secret bucket
  server_start "$(env_of original)" "$(binary_of original)" 9100 1 "$DIR/helper.log" "$ROOT_DIR/helper"
  server_wait "$SERVER_PID" 9100 "$DIR/helper.log"
  HELPER_PID=$SERVER_PID
  ENDPOINT=https://$HELPER_HOST
  ADMIN_MODE=$(admin_of original)
  if [ "$ADMIN_MODE" != none ]; then
    [ "$ADMIN_MODE" != client ] || client_alias s
    for t in a b; do
      read -r access secret <<<"${TIER_ACCOUNTS[$t]}"
      admin_svc_add "$ROOT_USER" "$access" "$secret" '' >/dev/null
    done
  fi
  for bucket in tierdst repldst; do
    must "$ENDPOINT" "$ROOT" s3api create-bucket --bucket "$bucket" >/dev/null
  done
  must "$ENDPOINT" "$ROOT" s3api put-bucket-versioning --bucket repldst --versioning-configuration Status=Enabled >/dev/null
}

# copy_drives <name>: a copy of the drives of the case; sets COPY and COPIES
copy_drives() {
  local drive
  COPY="$ROOT_DIR-$1" COPIES=()
  empty "$COPY"
  cp -a "$ROOT_DIR" "$COPY"
  for drive in "${DRIVES[@]}"; do COPIES+=("$COPY/${drive##*/}"); done
}

turns() {
  local first=$1 second=$2 before after drive bucket bad scratch changed since
  start "$first" 1-write "${DRIVES[@]}"
  write "$first" 1-write -
  look "$first" 1-write
  stop 1-write
  keep_records 1-write "$ROOT_USER" "$ROOT_PASSWORD"
  "$BED_READER" structure "${DRIVES[0]}" >"$DIR/structure-fresh.json"
  "$BED_DIR/drives.sh" plant "${DRIVES[@]}"
  PLANTED=1

  # control: the writer on a copy of its own drives; differences here are noise and not about compatibility
  copy_drives control
  before="$DIR/files-before" after="$DIR/files-after"
  "$BED_DIR/drives.sh" files "${COPIES[@]}" >"$before"
  start "$first" 1-control "${COPIES[@]}"
  look "$first" 1-control "$DIR/1-write.json" "1-write (same server restarted)"
  stop 1-control
  "$BED_DIR/drives.sh" files "${COPIES[@]}" >"$after"
  changed=$("$BED_DIR/drives.sh" changes "$before" "$after")
  note "1-control: files changed by a read-only run of $first" "$changed"
  empty "$COPY"

  if [ ${#DRIVES[@]} = 4 ]; then
    copy_drives degraded
    for drive in "${COPIES[@]:0:2}"; do
      for bucket in "$drive"/*/; do find "$bucket" -mindepth 1 -delete; done
    done
    start "$second" 2-degraded "${COPIES[@]}"
    scratch=$(mktemp -d)
    since=${EPOCHREALTIME/./}
    s3_view "$scratch" >"$DIR/2-degraded.json"
    took "2-degraded look: buckets and uploads" "$since"
    # reduced redundancy has one parity drive: losing two is beyond it
    bad=$(jq -c --slurpfile got "$DIR/2-degraded.json" '[.buckets | to_entries[] | .key as $b | .value.versions | to_entries[]
      | .key as $k | select($k | startswith("rrs") | not) | ($got[0].buckets[$b].versions[$k].body) as $other
      | select(.value.body != $other) | {key: "\($b)/\($k)", value: [.value.body, $other]}] | from_entries' "$DIR/1-write.json")
    note "2-degraded: bodies $second cannot rebuild from half of the drives" "$bad"
    stop 2-degraded
    empty "$COPY"
  fi

  "$BED_DIR/drives.sh" files "${DRIVES[@]}" >"$before"
  start "$second" 2-takeover "${DRIVES[@]}"
  look "$second" 2-takeover "$DIR/1-write.json" 1-write
  stop 2-takeover
  "$BED_DIR/drives.sh" files "${DRIVES[@]}" >"$after"
  changed=$("$BED_DIR/drives.sh" changes "$before" "$after")
  note "2-takeover: files changed by a read-only run of $second" "$changed"

  start "$second" 3-continue "${DRIVES[@]}"
  write "$second" 3-continue b
  look "$second" 3-continue
  stop 3-continue
  keep_records 3-continue ${TIER_ACCOUNTS[b]}

  start "$first" 4-handback "${DRIVES[@]}"
  look "$first" 4-handback "$DIR/3-continue.json" 3-continue
  write "$first" 4-handback a
  look "$first" 4-after-writes
  stop 4-handback
  keep_records 4-handback ${TIER_ACCOUNTS[a]}

  start "$second" 5-again "${DRIVES[@]}"
  look "$second" 5-again "$DIR/4-after-writes.json" 4-after-writes
  stop 5-again
}

# layout_of <layout>: sets DRIVE_COUNT and KMS
layout_of() {
  [ -n "${LAYOUT_DRIVES[$1]:-}" ] || { echo "unknown layout '$1'" >&2; return 2; }
  DRIVE_COUNT=${LAYOUT_DRIVES[$1]} KMS=${LAYOUT_KMS[$1]}
}

# prepare <directory> <root of the drives>: a clean case
prepare() {
  DIR=$1 ROOT_DIR=$2
  empty "$DIR"
  empty "$ROOT_DIR"
  mkdir -p "$DIR/ctx" "$ROOT_DIR"
  CTX="$DIR/ctx" PLANTED=
  trap stop_leftovers EXIT
}

one_case() {
  local layout=$1 first=$2 second i
  second=$(other_of "$first")
  layout_of "$layout"
  CALLS="$OUT/calls-$layout.tsv"
  prepare "$OUT/$layout-$first-first" "$DRIVES_ROOT/$layout-$first"
  PHASES="$DIR/phases"
  : >"$PHASES"
  DRIVES=()
  for ((i = 1; i <= DRIVE_COUNT; i++)); do DRIVES+=("$ROOT_DIR/d$i"); done
  mkdir -p "${DRIVES[@]}" "$ROOT_DIR/helper"
  : >"$DIR/records"
  start_helper
  turns "$first" "$second"
  server_stop "$HELPER_PID"
}

one_site() {
  local layout=$1 i site
  FIRST=$2
  SECOND=$(other_of "$FIRST")
  layout_of "$layout"
  CALLS="$OUT/calls-$layout.tsv"
  DIR="$OUT/$layout-$FIRST-first" ROOT_DIR="$DRIVES_ROOT/site-$layout-$FIRST"
  empty "$ROOT_DIR"
  mkdir -p "$DIR"
  trap stop_leftovers EXIT
  SITE_DRIVES=()
  for ((i = 1; i <= DRIVE_COUNT; i++)); do SITE_DRIVES+=("d$i"); done
  for site in "${SITES[@]}"; do mkdir -p "${SITE_DRIVES[@]/#/$ROOT_DIR/$site/}"; done
  : >"$DIR/site-report"
  : >"$DIR/site-failures"
  CTX="$DIR/ctx"
  site_case
  if [ -s "$DIR/site-failures" ]; then exit 1; fi
}

# --- the whole run ----------------------------------------------------------------------------------------------------

report_of() {
  [ -f "$1/notes" ] || return 0
  jq -cs --arg case "$2" '{$case, steps: (map({(.key): .value}) | add // {})}' "$1/notes" >"$1/report.json"
}

# compare_structure <layout>: the same operations on empty drives: what each server put there. A finding sets failed=1.
compare_structure() {
  local a="$OUT/$1-original-first/structure-fresh.json" b="$OUT/$1-ours-first/structure-fresh.json" out all unexplained x
  local differences reasonless
  [ -f "$a" ] && [ -f "$b" ] || return 0
  all=$(jq -cn -L "$BED_DIR" --slurpfile a "$a" --slurpfile b "$b" 'include "bed"; [structure_differences($a[0]; $b[0]; "")]')
  echo "$all" >"$OUT/$1-structure-diff.json"
  out=$("$BED_DIR/judge.sh" structure "$a" "$b") || [ $? = 1 ]
  [ -n "$out" ]
  differences=$(jq length <<<"$all")
  reasonless=$(jq length <<<"$out")
  echo "$1: $differences structural differences between the drives written by original and by ours, $reasonless without a stated reason"
  unexplained=$(jq -c '.[]' <<<"$out")
  [ -n "$unexplained" ] || return 0
  while IFS= read -r x; do echo "$1: FAILED: unexplained structural difference: ${x:0:600}"; done <<<"$unexplained"
  failed=1
}

# compare_writers <layout> <file of each writer's JSON> <key>...: sets failed=1 when a key is missing for a writer or differs
compare_writers() {
  local layout=$1 file=$2 written out side records lines x
  shift 2
  written='{}'
  for side in original ours; do
    records="$OUT/$layout-$side-first/$file"
    [ -f "$records" ] || continue
    records=$(if [ "$file" = records ]; then jq -cs from_entries "$records"; else cat "$records"; fi)
    written=$(jq -c --arg side "$side" --argjson records "$records" '.[$side] = $records' <<<"$written")
  done
  echo "$written" >"$OUT/written.json"
  out=$("$BED_DIR/judge.sh" writers "$OUT/written.json" "$@") || [ $? = 1 ]
  [ -n "$out" ]
  lines=$(jq -r \
    '.[] | "\(.key) is missing or differs between the writers: original \(.original | tojson), ours \(.ours | tojson)"' <<<"$out")
  [ -n "$lines" ] || return 0
  while IFS= read -r x; do echo "$layout: FAILED: $x"; done <<<"$lines"
  failed=1
}

main() {
  local layout first failed=0 orders started dir states=() phases since
  read -ra orders <<<"${BED_FIRST:-original ours}"
  [ "${BED_SELF:-0}" != 1 ] || echo "SELF CHECK: the server under test plays both sides; this proves nothing about compatibility"
  for layout in ${BED_LAYOUTS:-single erasure nokms}; do
    started=$SECONDS
    layout_of "$layout"
    : >"$OUT/calls-$layout.tsv"
    for first in "${orders[@]}"; do
      echo "=== $layout, $first writes first"
      dir="$OUT/$layout-$first-first"
      if ! bash "$BED_DIR/bed.sh" case "$layout" "$first"; then
        failed=1
        echo "  ABORTED: $layout, $first writes first"
        [ ! -d "$dir" ] || DIR=$dir note ABORTED true
      fi
      report_of "$dir" "$layout, $first writes first"
      if [ -s "$dir/unexpected" ]; then
        failed=1
        echo "  FAILED: $(wc -l <"$dir/unexpected") differences that bed.jq does not accept, the first of them:"
        head -n 30 "$dir/unexpected" | cut -c1-300 | sed "s/^/    /"
      fi
      [ ! -s "$dir/failures" ] || failed=1
    done
    compare_structure "$layout"
    compare_writers "$layout" records 1-write 3-continue 4-handback
    for first in "${orders[@]}"; do
      echo "=== $layout, $first writes first, site replication"
      since=${EPOCHREALTIME/./}
      bash "$BED_DIR/bed.sh" site "$layout" "$first" || failed=1
      PHASES="$OUT/$layout-$first-first/phases" took "site replication" "$since"
    done
    states=()
    for first in 1-add 2-edit 3-handback; do states+=("state $first siteA" "state $first siteB"); done
    compare_writers "$layout" site.json "${states[@]}"
    echo "=== $layout: calls of each kind"
    CALLS="$OUT/calls-$layout.tsv"
    coverage_of_calls || { failed=1; echo "$layout: FAILED: not every kind of call went through the AWS CLI"; }
    echo "=== $layout: seconds of each phase; columns: ${orders[*]} writing first, then both together"
    phases=()
    for first in "${orders[@]}"; do phases+=("$OUT/$layout-$first-first/phases"); done
    phase_table "${phases[@]}"
    echo "$layout: took $((SECONDS - started)) s"
  done
  if [ "$failed" != 0 ]; then exit 1; fi
}

export PAYLOADS HOME=/tmp/bed-home
mkdir -p "$PAYLOADS" "$HOME" "$OUT"
case ${1:-} in
  case) one_case "$2" "$3" ;;
  site) one_site "$2" "$3" ;;
  '') main ;;
  *) echo "usage: bed.sh [case|site <layout> <first>]" >&2; exit 2 ;;
esac
