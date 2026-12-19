#!/bin/sh
# TEMPORARY (tmp branch only): which reconciled-delete test reaches the end of the pools loop, run after run.
cd /work
N="${LOOPS:-25}"
OUT=/work/.check/cov/loop
mkdir -p "$OUT"
cargo test -p s3lite-pools --lib --no-run >/dev/null 2>&1
i=1
while [ "$i" -le "$N" ]; do
  cargo test -p s3lite-pools --lib -- delete --test-threads=1 --nocapture 2>&1 | grep -E "^PROBE|^test .* \.\.\. " | sed 's/^test \(.*\) \.\.\. .*/TEST \1/' > "$OUT/run$i.txt"
  i=$((i+1))
done
# per run: the PROBE lines with the test that precedes them (the test line is printed after its output, so attach to the next TEST line)
for f in "$OUT"/run*.txt; do
  awk '/^PROBE/{buf=buf "|" $0; next} /^TEST/{ if (buf!="") print $2 buf; buf=""}' "$f" | sort > "$f.tests"
done
cat "$OUT"/run*.txt.tests | sort | uniq -c | sort -n | awk -v n="$N" '$1 < n' | cut -c1-500
echo "== done"
