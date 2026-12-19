#!/bin/sh
# TEMPORARY (tmp branch only): N instrumented runs of the delete tests; the counters of delete_in_each_pool per run.
cd /work
N="${LOOPS:-60}"
PATH="$(echo /usr/local/rustup/toolchains/*/lib/rustlib/x86_64-unknown-linux-gnu/bin):$PATH"
export PATH
OUT=/work/.check/cov/loop
mkdir -p "$OUT"
i=1
while [ "$i" -le "$N" ]; do
  cargo llvm-cov clean --profraw-only
  cargo llvm-cov --branch -p s3lite-pools --lib --no-report -- delete >"$OUT/test$i.txt" 2>&1 || { tail -20 "$OUT/test$i.txt"; exit 1; }
  llvm-profdata merge -sparse -o "$OUT/run.profdata" "$CARGO_TARGET_DIR"/llvm-cov-target/*.profraw
  llvm-profdata show --all-functions --counts "$OUT/run.profdata" | awk '
    /^  [^ ].*:$/ { name=$0; next }
    /Block counts:/ { if (name ~ /pools_delete.*delete_in_each_pool/ && $0 ~ /[0-9]/) { s=$0; sub(/.*\[/,"",s); sub(/\].*/,"",s); n=split(s,a,", "); print "counter3=" (a[3]+0==0 ? "ZERO" : "hit") } }' > "$OUT/run$i.c"
  rm -f "$OUT/test$i.txt"
  i=$((i+1))
done
echo "== runs by the state of counter 3 of delete_in_each_pool"
cat "$OUT"/run*.c | sort | uniq -c
