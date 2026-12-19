#!/bin/sh
# TEMPORARY (tmp branch only): N instrumented runs of the pools unit tests, one export per run.
cd /work
N="${LOOPS:-25}"
IGNORE='(^|/)(tests|benches|examples|testkit)/|(^|/)tests?\.rs$|_tests?\.rs$|_tests?/'
mkdir -p .check/cov/loop
i=1
while [ "$i" -le "$N" ]; do
  cargo llvm-cov clean --profraw-only
  cargo llvm-cov --branch -p s3lite-pools --lib --json --output-path /work/.check/cov/loop/full$i.json --ignore-filename-regex "$IGNORE" >/dev/null 2>.check/cov/loop/err.txt || { tail -5 .check/cov/loop/err.txt; exit 1; }
  echo "run $i done"
  i=$((i+1))
done
