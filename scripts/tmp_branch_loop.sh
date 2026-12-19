#!/bin/sh
# TEMPORARY (tmp branch only): N instrumented runs of the pools unit tests; per run, the counters that stayed at zero.
cd /work
N="${LOOPS:-100}"
PATH="$(echo /usr/local/rustup/toolchains/*/lib/rustlib/x86_64-unknown-linux-gnu/bin):$PATH"
export PATH
OUT=/work/.check/cov/loop
mkdir -p "$OUT"
i=1
while [ "$i" -le "$N" ]; do
  cargo llvm-cov clean --profraw-only
  cargo llvm-cov --branch -p s3lite-pools --lib --no-report >"$OUT/test$i.txt" 2>&1 || { tail -20 "$OUT/test$i.txt"; exit 1; }
  llvm-profdata merge -sparse -o "$OUT/run.profdata" "$CARGO_TARGET_DIR"/llvm-cov-target/*.profraw
  llvm-profdata show --all-functions --counts "$OUT/run.profdata" | awk '
    /^  [^ ].*:$/ { name=$0; next }
    /Block counts:/ { if (name ~ /s3lite_pools/) { s=$0; sub(/.*\[/,"",s); sub(/\].*/,"",s); n=split(s,a,", "); z=""; for(k=1;k<=n;k++) if (a[k]+0==0) z=z k ","; if (z!="") print name " zero:" z } }' | sort > "$OUT/run$i.zero"
  grep -E "^test result" "$OUT/test$i.txt" | head -1
  echo "run $i: $(wc -l < "$OUT/run$i.zero") functions with a zero counter"
  rm -f "$OUT/test$i.txt"
  i=$((i+1))
done
