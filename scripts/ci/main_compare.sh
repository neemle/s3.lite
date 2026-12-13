#!/usr/bin/env bash
# Compare the failing tests of a pull request with a clean checkout of its base commit (DOS-295).
#
#   scripts/ci/main_compare.sh failed <branch.log>             print the failing tests of a libtest log, one "<binary>\t<test>" per line
#   scripts/ci/main_compare.sh compare <branch.log> <main.log> print the table; exit 1 unless every failure is pre-existing
#
# A failing test is
#   pre-existing  when it FAILED in the same binary on the base commit as well AND wrote the same failure there,
#   new           in every other case.
# The answer is "pre-existing only" only if, besides that, the branch log is fully accounted for: every binary ended with its
# `test result` line, its count of failures matches the failures named, and cargo reported nothing else (an abort, a crash, a
# build error), and the log reaches the list of failed targets cargo prints last. Anything the script cannot account for is new.
set -euo pipefail
export LC_ALL=C
READER=$(cd "$(dirname "$0")" && pwd)/main_compare.awk

usage() { sed -n '2,12p' "$0" >&2; exit 2; }
# logs <file>...: every log must be readable, and each needs one line so that the reader counts it as a log of its own
logs() {
  local n=0 log
  for log in "$@"; do
    n=$((n + 1))
    [ -r "$log" ] || { echo "cannot read $log" >&2; exit 2; }
    { cat "$log"; echo; } >"$work/$n.log"
  done
}

work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
case "${1:-}" in
  failed)
    [ $# -ge 2 ] || usage
    logs "$2"
    awk -v mode=failed -f "$READER" "$work/1.log"
    ;;
  compare)
    [ $# -eq 3 ] || usage
    logs "$2" "$3"
    awk -v mode=compare -f "$READER" "$work/1.log" "$work/2.log"
    ;;
  *) usage ;;
esac
