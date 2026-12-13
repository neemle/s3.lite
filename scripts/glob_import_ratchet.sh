#!/usr/bin/env bash
# Glob-import ratchet (owner rule 2026-11-22: no preludes, no cross-module glob imports hiding the real dependencies).
#
# Counts per crate the `use path::*;` declarations of Rust sources: `private` (an import that hides dependencies: the goal is
# zero) and `reexport` (`pub use path::*;` of a module facade, listed separately).  `use super::*;` inside a test module (a file
# named tests.rs / *_tests.rs / tests_*, a file under tests/, or the part of a file after its first `#[cfg(test)]`) is allowed
# and not counted.  Counts may only go down (arch/glob_import_baseline.json); a crate that is not in the baseline starts at zero.
#
#   scripts/glob_import_ratchet.sh check | update [--force] | report
# RATCHET_ROOT judges another tree (the tests of this script).
set -euo pipefail
export LC_ALL=C
ROOT=${RATCHET_ROOT:-$(cd "$(dirname "$0")/.." && pwd)}
BASELINE=$ROOT/arch/glob_import_baseline.json
cmd=${1:-check}
force=0
for argument in "$@"; do if [ "$argument" = --force ]; then force=1; fi; done
TAB=$(printf '\t')

work=$(mktemp -d); trap 'rm -rf "$work"' EXIT

# the Rust sources below one directory; a source folder called `target` is a source, a cargo build directory is left out
sources() {
  [ -d "$1" ] || return 0
  find -H "$1" -mindepth 1 \
    \( -type d \( -name node_modules -o -name fixtures -o -name .git \) -prune \) -o \
    \( -type d -name target -exec sh -c 'test -e "${1%/target}/Cargo.toml" || test -e "$1/CACHEDIR.TAG"' sh {} \; -prune \) -o \
    \( \( -type f -o -type l \) -name '*.rs' -print0 \)
}

# one "private reexport" line per file: a declaration starts a line, ends at the next `;` (it may span lines) and holds `::*`
# shellcheck disable=SC2016
COUNT='
function flush_file(    i, j, statement, end, prefix, first, is_public, is_test, name, cut) {
  if (file == "") return
  name = file; sub(/.*\//, "", name)
  is_test = index(file, "/tests/") > 0 || name == "tests.rs" || name ~ /_tests\.rs$/ || name ~ /^tests_/
  cut = 0
  for (i = 1; i <= total; i++) if (text[i] ~ /^[ \t]*#\[cfg\(test\)\]/) { cut = i; break }
  private = 0; reexport = 0
  for (i = 1; i <= total; i++) {
    first = text[i]; j = i
    # a visibility may span lines: `pub(in` on one line, `crate::x) use` on a later one
    if (first ~ /^[ \t]*pub\([^)]*$/) while (index(first, ")") == 0 && j < total) first = first "\n" text[++j]
    if (first !~ /^[ \t]*(pub(\([^)]*\))?[ \t]+)?use([ \t]|$)/) continue
    is_public = first ~ /^[ \t]*pub/
    match(first, /^[ \t]*(pub(\([^)]*\))?[ \t]+)?use/)
    statement = substr(first, RLENGTH + 1) "\n"
    if (statement !~ /^[ \t]/) continue
    while (index(statement, ";") == 0 && j < total) statement = statement text[++j] "\n"
    end = index(statement, ";")
    if (end == 0 || index(substr(statement, 2, end - 2), "::*") == 0) continue
    if (is_public) reexport++
    else if (first ~ /^[ \t]*use[ \t]+(super::)+\*;/ && (is_test || (cut && i > cut))) { }
    else private++
    i = j
  }
  if (private || reexport) print private, reexport
}
FNR == 1 { flush_file(); file = FILENAME; total = 0; split("", text) }
{ sub(/\r$/, ""); text[++total] = $0 }
END { flush_file() }
'

# "crate<TAB>private<TAB>reexport" of one crate, from its source directories
count_crate() {
  local name=$1 top; shift
  for top in "$@"; do (cd "$ROOT" && sources "$top"); done |
    (cd "$ROOT" && xargs -0 -r awk "$COUNT") |
    awk -v crate="$name" '{ private += $1; reexport += $2 } END { if (private || reexport) printf "%s\t%d\t%d\n", crate, private, reexport }'
}

{
  count_crate s3lite src tests
  if [ -d "$ROOT/crates" ]; then
    # listed into a file first: a listing that fails ends the script
    find -H "$ROOT/crates" -mindepth 1 -maxdepth 1 \( -type d -o -type l \) -print0 >"$work/listed"
    sort -z "$work/listed" >"$work/crates"
    while IFS= read -r -d '' directory; do
      name=${directory##*/}
      case $name in *[$'\t\n']*) echo "glob import ratchet: a crate name holds a tab or a newline" >&2; exit 2 ;; esac
      count_crate "$name" "crates/$name"
    done <"$work/crates"
  fi
} >"$work/now"

total=$(awk -F'\t' '{ private += $2; reexport += $3 } END { printf "{\047private\047: %d, \047reexport\047: %d}", private, reexport }' "$work/now")
if [ -f "$BASELINE" ]; then base=$(cat "$BASELINE"); else base='{}'; fi
jq -es 'length == 1 and (.[0] | type) == "object"' <<<"$base" >/dev/null ||
  { echo "glob import ratchet: $BASELINE is not one JSON object" >&2; exit 2; }
jq -r 'to_entries[] | "\(.key)\t\(.value.private // "")\t\(.value.reexport // "")"' <<<"$base" | tr -d '\r' >"$work/base"

case $cmd in
  report)
    sort -t "$TAB" -k2,2nr -s "$work/now" | awk -F'\t' '{ printf "%-28s private %4d  reexport %4d\n", $1, $2, $3 }'
    echo "total $total"
    ;;
  update)
    if [ "$force" != 1 ]; then
      awk -F'\t' '
        FILENAME == ARGV[1] { private[$1] = $2; reexport[$1] = $3; next }
        ($1 in private) && private[$1] != "" && $2 + 0 > private[$1] + 0 { printf "refusing to raise %s private: %d > %d\n", $1, $2, private[$1]; exit 1 }
        ($1 in reexport) && reexport[$1] != "" && $3 + 0 > reexport[$1] + 0 { printf "refusing to raise %s reexport: %d > %d\n", $1, $3, reexport[$1]; exit 1 }
      ' "$work/base" "$work/now" || exit 1
    fi
    jq -Rn '[inputs | split("\t") | {key: .[0], value: {private: (.[1] | tonumber), reexport: (.[2] | tonumber)}}] | from_entries' <"$work/now" |
      jq -S -a --indent 1 . | tr -d '\r' >"$BASELINE"
    echo "baseline written: $total"
    ;;
  *)
    awk -F'\t' '
      FILENAME == ARGV[1] { private[$1] = $2 + 0; reexport[$1] = $3 + 0; next }
      $2 + 0 > private[$1] + 0 { printf "glob import ratchet: %s private: %d (baseline %d)\n", $1, $2, private[$1] }
      $3 + 0 > reexport[$1] + 0 { printf "glob import ratchet: %s reexport: %d (baseline %d)\n", $1, $3, reexport[$1] }
    ' "$work/base" "$work/now" >"$work/bad"
    cat "$work/bad"
    if [ -s "$work/bad" ]; then verdict=FAILED; status=1; else verdict=ok; status=0; fi
    echo "glob import ratchet: $verdict $total"
    exit $status
    ;;
esac
