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
# a carriage return ends a line with or without a newline after it
{
  sub(/\r$/, ""); parts = split($0, part, /\r/)
  if (parts == 0) text[++total] = ""
  for (p = 1; p <= parts; p++) text[++total] = part[p]
}
END { flush_file() }
'

# adds one {name, private, reexport} object of the sources of these directories to $work/counted; the name travels as a
# JSON string, so no character of it is read as a separator or an escape
count_crate() {
  local name=$1 top private reexport; shift
  for top in "$@"; do (cd "$ROOT" && sources "$top"); done |
    (cd "$ROOT" && xargs -0 -r awk "$COUNT") |
    awk '{ private += $1; reexport += $2 } END { printf "%d %d\n", private, reexport }' >"$work/sum"
  read -r private reexport <"$work/sum"
  jq -cn --arg name "$name" --argjson private "$private" --argjson reexport "$reexport" '{$name, $private, $reexport}' \
    >>"$work/counted"
}

count_crate s3lite src tests
if [ -d "$ROOT/crates" ]; then
  # listed into a file first: a listing that fails ends the script
  find -H "$ROOT/crates" -mindepth 1 -maxdepth 1 \( -type d -o -type l \) -print0 >"$work/listed"
  sort -z "$work/listed" >"$work/crates"
  # a name that is not UTF-8 would not survive as a JSON string
  iconv -f utf-8 -t utf-8 "$work/crates" >/dev/null ||
    { echo "glob import ratchet: a crate name is not UTF-8" >&2; exit 2; }
  while IFS= read -r -d '' directory; do
    name=${directory##*/}
    count_crate "$name" "crates/$name"
  done <"$work/crates"
fi
# one entry per name: directories that share a name (src/ and crates/s3lite) share its cap
jq -s 'reduce .[] as $c ({}; .[$c.name] |= {private: (.private + $c.private), reexport: (.reexport + $c.reexport)})
  | with_entries(select(.value.private > 0 or .value.reexport > 0))' "$work/counted" >"$work/now"

# a byte order mark or a NUL byte would be dropped on the way to jq, and jq reads a lone surrogate as U+FFFD
if [ -f "$BASELINE" ] && { head -c3 "$BASELINE" | LC_ALL=C grep -q $'\xef\xbb\xbf' ||
  [ "$(tr -d '\000' <"$BASELINE" | wc -c)" -ne "$(wc -c <"$BASELINE")" ]; }; then
  echo "glob import ratchet: $BASELINE has a byte order mark or a NUL byte" >&2; exit 2
fi
if [ -f "$BASELINE" ]; then base=$(cat "$BASELINE"); else base='{}'; fi
jq -es 'length == 1 and (.[0] | type) == "object" and all(.[0][]; type == "object" and all(.[]; type == "number"))
  and all(.[0] | keys[]; explode | index(65533) == null)' \
  <<<"$base" >/dev/null || { echo "glob import ratchet: $BASELINE is not one JSON object of numbers" >&2; exit 2; }

# q <program>: a jq program over the counts, $base at hand, raw output
q() { jq -r --argjson base "$base" "$@" "$work/now" | tr -d '\r'; }
total=$(q --arg quote "'" '"{\($quote)private\($quote): \([.[].private] | add // 0), \($quote)reexport\($quote): \([.[].reexport] | add // 0)}"')

case $cmd in
  report)
    q 'def left($n): if length >= $n then . else . + (" " * ($n - length)) end;
       def right($n): tostring | if length >= $n then . else (" " * ($n - length)) + . end;
       to_entries | sort_by(-.value.private)[]
       | "\(.key | left(28)) private \(.value.private | right(4))  reexport \(.value.reexport | right(4))"'
    echo "total $total"
    ;;
  update)
    if [ "$force" != 1 ]; then
      refused=$(q 'first(to_entries[] | .key as $name | .value | to_entries[]
        | select($base[$name][.key] != null and .value > $base[$name][.key])
        | "refusing to raise \($name) \(.key): \(.value) > \($base[$name][.key])") // empty')
      [ -z "$refused" ] || { printf '%s\n' "$refused"; exit 1; }
    fi
    jq -S -a --indent 1 . "$work/now" | tr -d '\r' >"$BASELINE"
    echo "baseline written: $total"
    ;;
  *)
    q 'to_entries[] | .key as $name | .value | to_entries[]
       | select(.value > ($base[$name][.key] // 0))
       | "glob import ratchet: \($name) \(.key): \(.value) (baseline \($base[$name][.key] // 0))"' >"$work/bad"
    cat "$work/bad"
    if [ -s "$work/bad" ]; then verdict=FAILED; status=1; else verdict=ok; status=0; fi
    echo "glob import ratchet: $verdict $total"
    exit $status
    ;;
esac
