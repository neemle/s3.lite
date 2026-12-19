#!/bin/sh
# TEMPORARY (tmp branch only): N instrumented runs of the delete tests of the pools crate, with and without parallel tests;
# per run, the counters of the crate that stayed at zero.
cd /work
N="${LOOPS:-100}"
PATH="$(echo /usr/local/rustup/toolchains/*/lib/rustlib/x86_64-unknown-linux-gnu/bin):$PATH"
export PATH
BASE=/work/.check/cov/loop
for label in parallel serial; do
  OUT="$BASE/$label"
  mkdir -p "$OUT"
  i=1
  while [ "$i" -le "$N" ]; do
    cargo llvm-cov clean --profraw-only
    if [ "$label" = serial ]; then
      cargo llvm-cov --branch -p s3lite-pools --lib --no-report -- delete --test-threads=1 >"$OUT/test$i.txt" 2>&1 || { tail -20 "$OUT/test$i.txt"; exit 1; }
    else
      cargo llvm-cov --branch -p s3lite-pools --lib --no-report -- delete >"$OUT/test$i.txt" 2>&1 || { tail -20 "$OUT/test$i.txt"; exit 1; }
    fi
    llvm-profdata merge -sparse -o "$OUT/run.profdata" "$CARGO_TARGET_DIR"/llvm-cov-target/*.profraw
    llvm-profdata show --all-functions --counts "$OUT/run.profdata" | awk '
      /^  [^ ].*:$/ { name=$0; next }
      /Block counts:/ { if (name ~ /s3lite_pools/) { s=$0; sub(/.*\[/,"",s); sub(/\].*/,"",s); n=split(s,a,", "); z=""; for(k=1;k<=n;k++) if (a[k]+0==0) z=z k ","; if (z!="") print name " zero:" z " counters:" s } }' | sort > "$OUT/run$i.zero"
    echo "$label run $i: $(grep -E '^test result' "$OUT/test$i.txt" | head -1) zero-counter functions: $(wc -l < "$OUT/run$i.zero")"
    rm -f "$OUT/test$i.txt"
    i=$((i+1))
  done
done
