# Assertions of the shell tests of the scripts (scripts/tests/run.sh). Sourced, not run.
set -uo pipefail
export LC_ALL=C
SCRIPTS=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
TMP=$(mktemp -d); trap 'rm -rf "$TMP"' EXIT
CHECKS=0 FAILURES=0

fail() { FAILURES=$((FAILURES + 1)); printf 'FAIL %s: %s\n' "${FUNCNAME[2]:-?}" "$1"; }
# eq <what> <expected> <got>
eq() { CHECKS=$((CHECKS + 1)); [ "$2" = "$3" ] || fail "$1
  expected: $2
  got:      $3"; }
# has <what> <needle> <haystack>
has() { CHECKS=$((CHECKS + 1)); case $3 in *"$2"*) ;; *) fail "$1: '$2' is not in
$3" ;; esac; }
# run <command...>: sets OUT (both streams) and CODE
run() { OUT=$("$@" 2>&1); CODE=$?; }
# every test_* function of the calling file, then the verdict; a file that checked nothing fails
run_tests() {
  local test
  for test in $(declare -F | awk '$3 ~ /^test_/ { print $3 }'); do "$test"; done
  echo "$(basename "$0"): $CHECKS checks, $FAILURES failed"
  [ "$FAILURES" = 0 ] && [ "$CHECKS" -gt 0 ]
}
