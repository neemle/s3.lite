#!/usr/bin/env bash
# The per-crate ratchet of the integration-only coverage (scripts/cov_integration.sh check and update).
. "$(dirname "$0")/lib.sh"
SCRIPT="$SCRIPTS/cov_integration.sh"

# export_of <covered lines> <total lines>: a summary with one file of s3lite-hash and one of the root package
export_of() {
  FIXTURE=$(mktemp -d "$TMP/cov.XXXXXX")
  cat >"$FIXTURE/summary.json" <<EOF
{"data":[{"files":[
 {"filename":"/work/crates/s3lite-hash/src/a.rs","summary":{"lines":{"count":$2,"covered":$1},"functions":{"count":2,"covered":1},
  "regions":{"count":4,"covered":2},"branches":{"count":0,"covered":0}}},
 {"filename":"/work/src/main.rs","summary":{"lines":{"count":6,"covered":0},"functions":{"count":1,"covered":0},
  "regions":{"count":6,"covered":0},"branches":{"count":0,"covered":0}}}
]}]}
EOF
}
# baseline <covered> <total>: the baselines of a directory, taken from such a measurement
baseline() {
  export_of "$1" "$2"
  BASE="$FIXTURE/base"
  run "$SCRIPT" update "$FIXTURE/summary.json" "$BASE"
}
check_of() { export_of "$1" "$2"; run "$SCRIPT" check "$FIXTURE/summary.json" "$BASE"; }

test_the_table_names_each_crate_and_its_share() {
  baseline 50 100; eq written 0 "$CODE"
  check_of 50 100; eq "the baseline itself passes" 0 "$CODE"
  has "crate row" "| s3lite-hash | 50% (50/100) | 50% (1/2) | 50% (2/4) | n/a (0/0) | ok |" "$OUT"
  has "root package" "| s3lite | 0% (0/6)" "$OUT"
  has total "| **total** | 47.16% (50/106)" "$OUT"
}
test_a_crate_below_the_baseline_fails() {
  baseline 50 100
  check_of 49 100; eq "a dropped share" 1 "$CODE"
  has verdict "FAIL: regression in lines (was 50% (50/100))" "$OUT"
  check_of 60 120; eq "more uncovered lines at the same share" 1 "$CODE"
}
test_a_crate_without_a_baseline_fails() {
  export_of 50 100
  run "$SCRIPT" check "$FIXTURE/summary.json" "$FIXTURE/none"; eq failed 1 "$CODE"
  has verdict "FAIL: no baseline" "$OUT"
}
test_an_update_raises_and_never_lowers() {
  baseline 50 100
  export_of 40 100; run "$SCRIPT" update "$FIXTURE/summary.json" "$BASE"; eq ran 0 "$CODE"
  eq "kept at the higher value" 50 "$(jq -r .lines.covered "$BASE/s3lite-hash.json")"
  export_of 70 100; run "$SCRIPT" update "$FIXTURE/summary.json" "$BASE"
  eq raised 70 "$(jq -r .lines.covered "$BASE/s3lite-hash.json")"
}
test_a_missing_summary_fails() {
  run "$SCRIPT" check "$TMP/nothing.json" "$TMP/none"
  eq failed 1 "$((CODE != 0))"
}

# points_of <count of the second region>: the list of a full export with one file of s3lite-hash, whose branch is in two
# instantiations, in $FIXTURE/points.gz
points_of() {
  FIXTURE=$(mktemp -d "$TMP/points.XXXXXX")
  cat >"$FIXTURE/full.json" <<EOF
{"data":[{"files":[{"filename":"/work/crates/s3lite-hash/src/a.rs",
 "segments":[[1,1,3,true,true,false],[2,5,$1,true,true,false],[3,1,0,false,false,false],[4,1,7,true,true,true]],
 "branches":[[2,8,2,9,1,0,0,0,4],[2,8,2,9,0,0,0,0,4]]}]}]}
EOF
  run "$SCRIPT" points "$FIXTURE/full.json"
  printf '%s\n' "$OUT" | gzip >"$FIXTURE/points.gz"
}
test_points_names_each_region_and_branch_side_once() {
  points_of 0; eq ran 0 "$CODE"
  eq "the regions that start a count, and each side over the instantiations" \
    "$(printf 'crates/s3lite-hash/src/a.rs\t%s\t%s\t%s\n' 1:1 region 1 2:5 region 0 2:8 false 0 2:8 true 1)" "$OUT"
}
test_flips_names_what_two_runs_do_not_agree_on() {
  points_of 0; local first="$FIXTURE/points.gz"
  points_of 2
  run "$SCRIPT" flips "$first" "$FIXTURE/points.gz"
  eq ran 0 "$CODE"
  eq "one region" "crates/s3lite-hash/src/a.rs:2:5 region 0>1" "$OUT"
}

run_tests
