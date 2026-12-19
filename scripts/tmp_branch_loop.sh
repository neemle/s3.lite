#!/bin/sh
# TEMPORARY (tmp branch only): which delete test reaches the end of the pools loop, run after run.
cd /work
N="${LOOPS:-25}"
OUT=/work/.check/cov/loop
mkdir -p "$OUT"
cargo test -p s3lite-pools --lib --no-run >/dev/null 2>&1
i=1
while [ "$i" -le "$N" ]; do
  cargo test -p s3lite-pools --lib -- delete --test-threads=1 --nocapture 2>&1 | grep -E "^PROBE|^test .* \.\.\. " | sed 's/^test \(.*\) \.\.\. .*/TEST \1/' > "$OUT/run$i.txt"
  awk '/^TEST/{cur=$2; next} /^PROBE/{print cur " " $0}' "$OUT/run$i.txt" | sort > "$OUT/run$i.probes"
  i=$((i+1))
done
cat "$OUT"/run*.probes | sort | uniq -c | sort -n | awk -v n="$N" '$1 < n' | cut -c1-500
echo "== done"
