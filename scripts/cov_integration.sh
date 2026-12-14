#!/usr/bin/env bash
# Integration-only coverage per crate (DOS-334): every integration test target (`--test '*'`), never merged with `--lib`
# results, with baselines of its own that only go up.
#
#   scripts/cov_integration.sh run                        instrumented run in the dev container; writes .check/cov/integration.summary.json
#                                                         and integration.lcov, which names the lines and branches
#   scripts/cov_integration.sh check  <summary> [<dir>]   per-crate table (markdown); exit 1 on a regression or a crate without a baseline
#   scripts/cov_integration.sh update <summary> [<dir>]   write new and raised baselines to <dir>; a baseline is never lowered
#
# <dir> defaults to arch/coverage_integration, one <crate>.json per crate. Lines, functions, regions and branches are each a
# regression when the covered share drops or the number of uncovered items rises (the two rules of the unit ratchet). A crate
# below 100% does not fail by itself. `run` exits with the verdict of the tests and writes the summary also when tests fail.
# `check` and `update` need jq. Environment of `run`: that of scripts/dk.sh, and S3LITE_TEST_LIMIT, the seconds one test
# binary may take (default 2700). A binary over the limit is stopped and fails; its coverage is lost, the others still run.
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
SUMMARY=.check/cov/integration.summary.json
# test code is not measured (the same expression as scripts/cov_run.sh)
IGNORE='(^|/)(tests|benches|examples|testkit)/|(^|/)tests?\.rs$|_tests?\.rs$|_tests?/'

usage() { sed -n '2,16p' "$0" >&2; exit 2; }

# every package of the workspace: the root package and crates/*
packages() {
  local manifest
  echo s3lite
  for manifest in "$ROOT"/crates/*/Cargo.toml; do basename "$(dirname "$manifest")"; done
}

run() {
  cd "$ROOT"
  mkdir -p .check/cov
  rm -f "$SUMMARY"
  local name select=()
  # `report` without -p leaves out every crate but the root package
  while read -r name; do select+=(-p "$name"); done < <(packages)
  # stable rustc has branch coverage behind -Zcoverage-options=branch, which RUSTC_BOOTSTRAP=1 unlocks
  # shellcheck disable=SC2016 # expanded by the shell of the container
  MSYS_NO_PATHCONV=1 scripts/dk.sh env RUSTC_BOOTSTRAP=1 CARGO_TERM_COLOR=never \
    CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER="timeout -k 30 ${S3LITE_TEST_LIMIT:-2700}" sh -c '
    summary=$1; ignore=$2; shift 2
    cargo llvm-cov --branch --no-report --workspace --test "*" --locked --no-fail-fast 2>&1; tests=$?
    cargo llvm-cov --branch report "$@" --json --summary-only --output-path "/work/$summary" --ignore-filename-regex "$ignore" 2>&1; report=$?
    # line by line, to tell what differs between two runs
    cargo llvm-cov --branch report "$@" --lcov --output-path "/work/${summary%.summary.json}.lcov" --ignore-filename-regex "$ignore" 2>&1 || report=$?
    [ "$tests" = 0 ] || exit "$tests"
    exit "$report"
  ' sh "$SUMMARY" "$IGNORE" "${select[@]}"
}

# one JSON object per crate measured by the export: {"crate": .., "lines": {"covered": .., "total": ..}, ..}
measured() {
  jq -c '
    def kinds: ["lines", "functions", "regions", "branches"];
    def crate: sub("^/work/"; "")
      | if startswith("crates/") then split("/")[1] elif startswith("src/") then "s3lite" else null end;
    [ .data[].files[] | {crate: (.filename | crate), summary} | select(.crate != null) ]
    | group_by(.crate)[]
    | . as $files
    | reduce kinds[] as $k ({schema: "cov-integration/1", crate: $files[0].crate};
        .[$k] = {covered: ([$files[].summary[$k].covered // 0] | add), total: ([$files[].summary[$k].count // 0] | add)})
  ' "$1"
}

# $1 summary, $2 baseline directory. One JSON object with the measured crates and the baselines.
both() {
  local summary=$1 dir=$2 files
  [ -r "$summary" ] || { echo "cov_integration: no coverage summary at $summary" >&2; return 2; }
  shopt -s nullglob
  files=("$dir"/*.json)
  shopt -u nullglob
  jq -n --slurpfile now <(measured "$summary") --slurpfile base <(cat /dev/null ${files[@]+"${files[@]}"}) \
    --rawfile names <(packages) '
    {now: $now, base: $base, names: ($names | split("\n") | map(select(. != "")))}'
}

DEFS='
  def kinds: ["lines", "functions", "regions", "branches"];
  def dropped($b; $c): ($c.covered * $b.total < $b.covered * $c.total) or ($c.total - $c.covered > $b.total - $b.covered);
  def byname: map({key: .crate, value: .}) | from_entries;
  def worse($b; $c): [ kinds[] | select(. as $k | dropped($b[$k]; $c[$k])) ];
  def pct: if .total == 0 then "n/a" else "\((.covered * 10000 / .total | floor) / 100)%" end;
  def cell: "\(pct) (\(.covered)/\(.total))";
  def zero: reduce kinds[] as $k ({}; .[$k] = {covered: 0, total: 0});
'

check() {
  local data
  data=$(both "$1" "$2")
  jq -r "$DEFS"'
    (.now | byname) as $now | (.base | byname) as $base
    | if ($now | length) == 0 then "cov_integration: the summary holds no file of the workspace\n" | halt_error(1) else . end
    | [ (.names + (.base | map(.crate)) | unique)[] as $name
        | $now[$name] as $c | $base[$name] as $b
        | {name: $name, c: $c, b: $b, gone: (.names | index($name) | not)}
        | . + {verdict:
            (if .gone then "note: baseline of a crate that no longer exists"
             elif $c == null and $b == null then "no code measured"
             elif $b == null then "FAIL: no baseline"
             elif $c == null then (if [ kinds[] as $k | $b[$k].covered ] | add > 0 then "FAIL: no longer measured" else "ok" end)
             else (worse($b; $c) as $w
               | if ($w | length) > 0 then "FAIL: regression in " + ($w | map(. as $k | "\($k) (was \($b[$k] | cell))") | join(", "))
                 else "ok" end)
             end)} ] as $rows
    | (reduce ($now[]) as $c (zero; . as $sum | reduce kinds[] as $k ($sum; .[$k].covered += $c[$k].covered | .[$k].total += $c[$k].total))) as $total
    | "### Integration-only coverage per crate",
      "",
      "| crate | lines | functions | regions | branches | verdict |",
      "|---|---|---|---|---|---|",
      ($rows[] | . as $r
        | "| \(.name) | \([ kinds[] as $k | if $r.c == null then "-" else ($r.c[$k] | cell) end ] | join(" | ")) | \(.verdict) |"),
      "| **total** | \([ kinds[] as $k | $total[$k] | cell ] | join(" | ")) | |",
      "",
      "\($now | length) crates measured, \([ $rows[] | select(.verdict | startswith("FAIL")) ] | length) failed"
  ' <<<"$data"
  # the table is printed either way; the verdict is read off the same data
  jq -e "$DEFS"'
    (.now | byname) as $now | (.base | byname) as $base
    | [ .names[] as $name | $now[$name] as $c | $base[$name] as $b
        | select(if $b == null then $c != null
                 elif $c == null then ([ kinds[] as $k | $b[$k].covered ] | add) > 0
                 else (worse($b; $c) | length) > 0 end) ]
    | length == 0
  ' <<<"$data" >/dev/null
}

update() {
  local data line name dir=$2
  data=$(both "$1" "$dir")
  mkdir -p "$dir"
  while IFS= read -r line; do
    line=${line%$'\r'}
    name=$(jq -r .crate <<<"$line")
    jq . <<<"$line" >"$dir/$name.json"
    echo "baseline written: $name"
  done < <(jq -c "$DEFS"'
    (.base | byname) as $base
    | .now[] | . as $c | $base[.crate] as $b
    | select($b == null or ((worse($b; $c) | length) == 0 and $b != $c))' <<<"$data")
}

case "${1:-}" in
  run) [ $# = 1 ] || usage; run ;;
  check | update)
    [ $# = 2 ] || [ $# = 3 ] || usage
    "$1" "$2" "${3:-$ROOT/arch/coverage_integration}" ;;
  *) usage ;;
esac
