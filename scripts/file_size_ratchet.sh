#!/usr/bin/env bash
# File-size ratchet (owner rule 2026-11-22: crate files must be small, a folder per component, no part_NN slices).
#
# No Rust source file may exceed the limit (300 lines).  The files that are over today are the baseline
# (arch/file_size_baseline.json, `offenders`: path -> lines); a baseline file may only shrink, a file that is not in the
# baseline must stay within the limit.  Data tables and generated files are listed under `exempt` with the reason (they are
# capped at their recorded size, too).  Fixtures, build output and node_modules are not sources.
#
#   scripts/file_size_ratchet.sh check            exit 1 when a file grew past its baseline or a new file is over the limit
#   scripts/file_size_ratchet.sh update [--force] lower the baseline (refuses to raise a size or add an offender without --force)
#   scripts/file_size_ratchet.sh report           the offenders per crate
# RATCHET_ROOT judges another tree (the tests of this script).
set -euo pipefail
export LC_ALL=C
ROOT=${RATCHET_ROOT:-$(cd "$(dirname "$0")/.." && pwd)}
BASELINE=$ROOT/arch/file_size_baseline.json
cmd=${1:-check}
force=0
for argument in "$@"; do if [ "$argument" = --force ]; then force=1; fi; done

work=$(mktemp -d); trap 'rm -rf "$work"' EXIT

# every Rust source as "path relative to the root"; a source folder called `target` (logger/target) is a source, only a cargo
# build directory (a Cargo.toml beside it, or a CACHEDIR.TAG in it) is left out. A top folder that is a link is read.
sources() {
  local top
  for top in src tests crates; do
    [ -d "$ROOT/$top" ] || continue
    (cd "$ROOT" && find -H "$top" -mindepth 1 \
      \( -type d \( -name node_modules -o -name fixtures -o -name .git \) -prune \) -o \
      \( -type d -name target -exec sh -c 'test -e "${1%/target}/Cargo.toml" || test -e "$1/CACHEDIR.TAG"' sh {} \; -prune \) -o \
      \( \( -type f -o -type l \) -name '*.rs' -print0 \))
  done
}

# a byte order mark or a NUL byte would be dropped on the way to jq
if [ -f "$BASELINE" ] && { head -c3 "$BASELINE" | LC_ALL=C grep -q $'\xef\xbb\xbf' ||
  [ "$(tr -d '\000' <"$BASELINE" | wc -c)" -ne "$(wc -c <"$BASELINE")" ]; }; then
  echo "file size ratchet: $BASELINE has a byte order mark or a NUL byte" >&2; exit 2
fi
if [ -f "$BASELINE" ]; then base=$(cat "$BASELINE"); else base='{"limit": 300, "offenders": {}, "exempt": {}}'; fi
# one object; a cap that is not a number would compare as larger than every file, and jq reads a lone surrogate as U+FFFD
jq -es 'length == 1 and (.[0] | type == "object"
    and ({limit: 300, offenders: {}, exempt: {}} + . | (.limit | type) == "number"
      and (.offenders | type) == "object" and all(.offenders[]; type == "number")
      and (.exempt | type) == "object" and all(.exempt[]; (if type == "object" then .lines else . end | type) == "number"))
    and all(.. | objects | keys[]; explode | index(65533) == null))' <<<"$base" >/dev/null ||
  { echo "file size ratchet: $BASELINE is not one JSON object with numbers as caps" >&2; exit 2; }

# the paths stay NUL separated up to jq, where they become JSON strings: no character of a name is read as a separator
sources >"$work/files"
iconv -f utf-8 -t utf-8 "$work/files" >/dev/null || { echo "file size ratchet: a source name is not UTF-8" >&2; exit 2; }
# one number per path, in the order of the paths: the newline count, a last line without one counted as well
(cd "$ROOT" && xargs -0 -r awk 'BEGIN {
  for (i = 1; i < ARGC; i++) {
    lines = 0
    while ((more = (getline text < ARGV[i])) > 0) lines++
    if (more < 0) { print "file size ratchet: cannot read " ARGV[i] > "/dev/stderr"; exit 2 }
    close(ARGV[i])
    print lines
  }
}') <"$work/files" >"$work/counts"

# the offenders and, of them, those the baseline does not allow; an exempt entry overrides an offender entry of the same path
jq -n --rawfile files "$work/files" --slurpfile counts "$work/counts" --argjson base "$base" '
  ($files | split("\u0000")[:-1]) as $paths
  | if ($paths | length) != ($counts | length) then error("counted \($counts | length) of \($paths | length) sources") else . end
  | ($base.limit // 300) as $limit
  | (($base.offenders // {}) + ($base.exempt // {} | with_entries(.value |= if type == "object" then .lines else . end)))
    as $allowed
  | ([range($paths | length) | select($counts[.] > $limit) | {key: $paths[.], value: $counts[.]}]
     | sort_by(.key) | from_entries) as $over
  | {limit: $limit, listed: ($base.offenders // {} | length), exempt: ($base.exempt // {} | length), over: $over,
     bad: [$over | to_entries[] | .key as $path | .value as $lines
           | if ($allowed | has($path) | not) then "\($path): \($lines) lines (limit \($limit), not in the baseline)"
             elif $lines > $allowed[$path] then "\($path): \($lines) lines (baseline \($allowed[$path]))"
             else empty end]}' >"$work/result.json"

# q <program>: a jq program over the result, raw output
q() { jq -r "$@" "$work/result.json" | tr -d '\r'; }
limit=$(q .limit)
listed=$(q .listed)
exempt=$(q .exempt)
over=$(q '.over | length')
q '.bad[]' >"$work/bad"

case $cmd in
  report)
    q 'def left($n): if length >= $n then . else . + (" " * ($n - length)) end;
       def right($n): tostring | if length >= $n then . else (" " * ($n - length)) + . end;
       .limit as $limit
       | [.over | to_entries[]
          | {crate: (.key | split("/") | if .[0] == "crates" and length > 1 then .[1] else "(root)" end), lines: .value}]
       | group_by(.crate) | map({crate: .[0].crate, count: length, largest: (map(.lines) | max)})
       | sort_by(-.count, .crate)[]
       | "\(.crate | left(28)) \(.count | right(4)) files over \($limit), largest \(.largest)"'
    echo "total $over files over $limit (exempt: $exempt )"
    ;;
  update)
    if [ -s "$work/bad" ] && [ "$force" != 1 ]; then
      sed 's/^/refusing to raise: /' "$work/bad"
      exit 1
    fi
    jq -S -a --indent 1 --slurpfile result "$work/result.json" \
      '(.exempt // {}) as $exempt | .limit = $result[0].limit
       | .offenders = ($result[0].over | with_entries(select(.key as $path | $exempt | has($path) | not)))' \
      <<<"$base" | tr -d '\r' >"$BASELINE"
    echo "baseline written: $(jq -r '.offenders | length' "$BASELINE" | tr -d '\r') offenders, $exempt exempt"
    ;;
  *)
    sed 's/^/file size ratchet: /' "$work/bad"
    if [ -s "$work/bad" ]; then verdict=FAILED; status=1; else verdict=ok; status=0; fi
    echo "file size ratchet: $verdict - $over files over $limit (baseline $listed, exempt $exempt)"
    exit $status
    ;;
esac
