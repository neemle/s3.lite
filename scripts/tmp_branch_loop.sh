#!/bin/sh
# TEMPORARY (tmp branch only): which group of the delete tests flips a counter of delete_in_each_pool.
cd /work
N="${LOOPS:-30}"
PATH="$(echo /usr/local/rustup/toolchains/*/lib/rustlib/x86_64-unknown-linux-gnu/bin):$PATH"
export PATH
BASE=/work/.check/cov/loop
for filter in delete_versions_across_pools movement_and_replicated_deletes delete_paths_tests reconciled_delete_tests bulk_delete_tests; do
  OUT="$BASE/$filter"
  mkdir -p "$OUT"
  i=1
  while [ "$i" -le "$N" ]; do
    cargo llvm-cov clean --profraw-only
    cargo llvm-cov --branch -p s3lite-pools --lib --no-report -- "$filter" --test-threads=1 >"$OUT/test$i.txt" 2>&1 || { tail -20 "$OUT/test$i.txt"; exit 1; }
    llvm-profdata merge -sparse -o "$OUT/run.profdata" "$CARGO_TARGET_DIR"/llvm-cov-target/*.profraw
    llvm-profdata show --all-functions --counts "$OUT/run.profdata" | awk '
      /^  [^ ].*:$/ { name=$0; next }
      /Block counts:/ { if (name ~ /pools_delete.*delete_in_each_pool/) print $0 }' > "$OUT/run$i.counters"
    rm -f "$OUT/test$i.txt"
    i=$((i+1))
  done
  echo "== $filter"
  cat "$OUT"/run*.counters | sort | uniq -c
done
