#!/usr/bin/env bash
# Coverage of ONE crate while it is being worked on (not the final measurement): only the named test packages are built and run,
# in a persistent llvm-cov target on the server (incremental: the next call rebuilds what changed), and the report is cut to the crate.
#
#   scripts/cov_iter.sh <crate> "<packages of the tests>" "<cargo test selection>" [-- <libtest filter>...]
#   scripts/cov_iter.sh s3lite-tier "s3lite-tier" "-p s3lite-tier"                                      the tests of the crate itself
#   scripts/cov_iter.sh s3lite-bucket-meta "s3lite-services" "-p s3lite-services --test ab_buckets"     tests of another package, one binary
#
# Prints the gaps of the crate (scripts/cov_gaps.py) and keeps the region level export in .check/cov/<crate>.iter.json.
# The target /cargo-target/llvm-cov-iter-<crate> is never deleted here (only the profile data of the previous run is);
# `S3LITE_REMOTE_NAME=<name> scripts/dkr.sh --clean` removes it with the rest of the copy when the crate is done.
# The full workspace measurement (union) is for the final confirmation of a crate and takes a server slot (flock).
# Rules of the shared RAM disk: at most ONE iter target of a worker at a time (clean the previous crate's before the next), and no
# start while less than 12 GB are free (it waits, and says so after 20 minutes).
set -euo pipefail
cd "$(dirname "$0")/.."
waited=0
while :; do
  free_gb="$(ssh rnr5090 "df -BG --output=avail /dev/shm | tail -1 | tr -dc 0-9")"
  [ "${free_gb:-0}" -ge 12 ] && break
  echo "cov_iter: only ${free_gb} GB free on /dev/shm, waiting (${waited} min)"; sleep 60; waited=$((waited + 1))
  [ "$waited" -ge 20 ] && echo "cov_iter: waiting for more than 20 minutes: tell the coordinator"
done
crate="${1:?crate}"; packages="${2:?packages of the tests}"; selection="${3:?cargo test selection}"; shift 3
filter=()
if [ "${1:-}" = "--" ]; then shift; filter=("$@"); fi
export S3LITE_REMOTE_NAME="${S3LITE_REMOTE_NAME:-cov-iter-$crate}"
export S3LITE_TARGET_SUBDIR="${S3LITE_TARGET_SUBDIR:-cov-iter-$crate}"
report=(-p "$crate")
for package in $packages; do report+=(-p "$package"); done
ignore='(^|/)(tests|benches|examples|testkit)/|(^|/)tests?\.rs$|_tests?\.rs$|_tests?/'
target="/cargo-target/llvm-cov-iter-$crate"
filter_text=""
if [ ${#filter[@]} -gt 0 ]; then filter_text="-- ${filter[*]}"; fi
script="export RUSTC_BOOTSTRAP=1 CARGO_TARGET_DIR=$target CARGO_INCREMENTAL=0
mkdir -p /work/.check/cov
cargo llvm-cov clean --profraw-only
cargo llvm-cov --branch --no-report --no-fail-fast $selection --tests $filter_text
echo \"tests rc=\$?\"
cargo llvm-cov report --branch ${report[*]} --json --output-path /work/.check/cov/$crate.iter.json --ignore-filename-regex '$ignore'"
printf '%s\n' "$script" | scripts/dkr.sh scripts/dk.sh bash -s
mkdir -p .check/cov
scp -q "rnr5090:/dev/shm/s3lite/$S3LITE_REMOTE_NAME/src/.check/cov/$crate.iter.json" ".check/cov/$crate.iter.json"
python scripts/cov_gaps.py ".check/cov/$crate.iter.json" --file "crates/$crate/" | cut -c1-200 | grep -v "fn never"
