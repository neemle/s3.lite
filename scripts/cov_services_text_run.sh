#!/bin/sh
# Runs in the dev container (scripts/dk.sh sh scripts/cov_services_text_run.sh --lib -- --test-threads=6): tests with branch coverage of s3lite-services, then the gzip text report on stdout (read it with scripts/cov_text_report.py); the JSON summary lands in /work/cov.summary.json.
# runs inside the dev container: tests with coverage to stderr, gzip'd text report to stdout
set -e
cd /work
export RUSTC_BOOTSTRAP=1 CARGO_TERM_COLOR=never
T=$CARGO_TARGET_DIR
rm -rf $T/llvm-cov-target/debug/deps/pools-* 2>/dev/null || true
find $T -name '*.profraw' -delete 2>/dev/null || true
cargo llvm-cov --branch -p s3lite-services --no-report "$@" 1>&2 || echo "TESTS FAILED" 1>&2
cargo llvm-cov report --branch --json --summary-only --output-path /work/cov.summary.json -p s3lite-services --ignore-filename-regex '(^|/)(tests|benches|examples|testkit)/|(^|/)tests?\.rs$|_tests?\.rs$' 1>&2 || true
cargo llvm-cov report --branch --text -p s3lite-services --ignore-filename-regex '(^|/)(tests|benches|examples|testkit)/|(^|/)tests?\.rs$|_tests?\.rs$' 2>/dev/null | gzip -c
