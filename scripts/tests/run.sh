#!/usr/bin/env bash
# Every shell test of the scripts: scripts/tests/run.sh
set -u
cd "$(dirname "$0")"
status=0 found=0
for file in test_*.sh; do
  [ -f "$file" ] || continue
  found=$((found + 1))
  bash "$file" || status=1
done
[ "$found" -gt 0 ] || { echo "no shell test found" >&2; exit 1; }
exit $status
