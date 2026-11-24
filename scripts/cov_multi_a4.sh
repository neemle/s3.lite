#!/usr/bin/env bash
# One test run (selection) in the persistent llvm-cov target, then one report per crate:
#   cov_multi_a4.sh "<cargo test selection>" "<crate> <crate> ..." [-- filter]
set -euo pipefail
cd "$(dirname "$0")/.."
while :; do
  free_gb="$(ssh rnr5090 "df -BG --output=avail /dev/shm | tail -1 | tr -dc 0-9")"
  [ "${free_gb:-0}" -ge 12 ] && break
  echo "cov_multi: only ${free_gb} GB free, waiting"; sleep 60
done
selection="${1:?selection}"; crates="${2:?crates}"; shift 2
filter_text=""
if [ "${1:-}" = "--" ]; then shift; filter_text="-- ${*}"; fi
export S3LITE_REMOTE_NAME="${S3LITE_REMOTE_NAME:-cova4}"
export S3LITE_TARGET_SUBDIR="${S3LITE_TARGET_SUBDIR:-cov-iter-cova4}"
ignore='(^|/)(tests|benches|examples|testkit)/|(^|/)tests?\.rs$|_tests?\.rs$|_tests?/'
target="/cargo-target/llvm-cov-iter-cova4"
reports=""
for c in $crates; do
  reports="$reports
cargo llvm-cov report --branch -p $c --json --output-path /work/.check/cov/$c.iter.json --ignore-filename-regex '$ignore'"
done
script="export RUSTC_BOOTSTRAP=1 CARGO_TARGET_DIR=$target CARGO_INCREMENTAL=0
mkdir -p /work/.check/cov
cargo llvm-cov clean --profraw-only
cargo llvm-cov --branch --no-report --no-fail-fast $selection $filter_text || true
$reports"
printf '%s\n' "$script" | scripts/dkr.sh scripts/dk.sh bash -s 2>&1 | grep -E "^test result|FAILED|panicked|^error" | head -40
mkdir -p .check/cov
for c in $crates; do
  scp -q "rnr5090:/dev/shm/s3lite/$S3LITE_REMOTE_NAME/src/.check/cov/$c.iter.json" ".check/cov/$c.iter.json"
  echo "=== $c (union gaps still open)"
  python scripts/cov_gaps.py ".check/cov/$c.iter.json" --against .check/cov/union.json.gz --file "crates/$c/" | cut -c1-220 | grep -v "fn never"
done
