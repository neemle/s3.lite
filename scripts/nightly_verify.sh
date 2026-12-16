#!/usr/bin/env bash
# Nightly full verification of the workspace, run on the build host:
#   scripts/dkr.sh scripts/nightly_verify.sh            all stages except coverage
#   NIGHTLY_COVERAGE=1 scripts/dkr.sh scripts/nightly_verify.sh   plus the per-crate coverage ratchet (hours)
# Stages (each logs to .check/nightly/<stage>.log, the run continues after a failed stage, exit code 1 if any failed):
#   check    cargo check --workspace --all-targets with warnings denied
#   clippy   cargo clippy --workspace --all-targets, then scripts/clippy_ratchet.sh (limits, names, nothing may rise)
#   arch     scripts/archlint.py --cargo and the globals census
#   scripttests  the shell tests of the scripts (scripts/tests/run.sh)
#   pytests  the python tests of the scripts (scripts/tests)
#   test     cargo test --workspace --no-fail-fast
#   smoke    scripts/smoke/run.sh: build, single chunked tls erasure dist admin core repl pools bitrot restart
#   audit    cargo audit and cargo deny check (advisories, licences, bans, sources)
#   cover    (NIGHTLY_COVERAGE=1) scripts/cov_run.sh pkg <crate> for each crate with a baseline in arch/coverage
# Ratchets only go down: this script never rewrites a baseline.
set -u
cd "$(dirname "$0")/.."
OUT=.check/nightly; mkdir -p "$OUT"
FAILED=0; SUMMARY=()

stage() { # name command... : run, log, remember the verdict
  local name=$1; shift
  echo "### $name"
  if "$@" >"$OUT/$name.log" 2>&1; then SUMMARY+=("ok    $name"); else SUMMARY+=("FAIL  $name (see $OUT/$name.log)"); FAILED=1; fi
}

clippy_stage() {
  scripts/dk.sh cargo clippy --workspace --all-targets --message-format=json >"$OUT/clippy.json" 2>"$OUT/clippy.err" || return 1
  scripts/clippy_ratchet.sh "$OUT/clippy.json"
}

smoke_stage() {
  local scenario status=0
  scripts/smoke/run.sh build || return 1
  for scenario in single chunked tls erasure dist admin core repl pools bitrot restart; do
    scripts/smoke/run.sh "$scenario" || status=1
  done
  return $status
}

cover_stage() {
  local baseline package status=0
  for baseline in arch/coverage/*.json; do
    package=$(basename "$baseline" .json)
    scripts/cov_run.sh pkg "$package" || status=1
  done
  return $status
}

stage check env RUSTFLAGS="-D warnings" scripts/dk.sh cargo check --workspace --all-targets
stage clippy clippy_stage
stage arch bash -c 'python3 scripts/archlint.py --cargo && scripts/dk.sh cargo run --locked --release --manifest-path tools/arch-gates/Cargo.toml -- globals --check && scripts/dk.sh cargo run --locked --release --manifest-path tools/arch-gates/Cargo.toml -- appstate check && scripts/file_size_ratchet.sh check && scripts/glob_import_ratchet.sh check'
stage scripttests scripts/tests/run.sh
stage pytests python3 -m unittest discover -s scripts/tests -p 'test_*.py'
stage test scripts/dk.sh cargo test --workspace --no-fail-fast
stage smoke smoke_stage
stage audit bash -c 'scripts/dk.sh cargo audit && scripts/dk.sh cargo deny check'
[ "${NIGHTLY_COVERAGE:-0}" = 1 ] && stage cover cover_stage

echo; echo "== nightly verification"; printf '%s\n' "${SUMMARY[@]}"
exit $FAILED
