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

if [ -f "$BASELINE" ]; then base=$(cat "$BASELINE"); else base='{"limit": 300, "offenders": {}, "exempt": {}}'; fi
jq -es 'length == 1 and (.[0] | type) == "object"' <<<"$base" >/dev/null ||
  { echo "file size ratchet: $BASELINE is not one JSON object" >&2; exit 2; }
limit=$(jq -r '.limit // 300' <<<"$base" | tr -d '\r')
listed=$(jq -r '(.offenders // {}) | length' <<<"$base" | tr -d '\r')
exempt=$(jq -r '(.exempt // {}) | length' <<<"$base" | tr -d '\r')
# "lines<TAB>path"; an exempt entry overrides an offender entry of the same path
jq -r '((.offenders // {}) | to_entries[] | "\(.value)\t\(.key)"),
       ((.exempt // {}) | to_entries[] | "\(.value | if type == "object" then .lines else . end)\t\(.key)")' <<<"$base" |
  tr -d '\r' >"$work/allowed"

# newline count, a last line without one counted as well (an empty file has no line)
sources >"$work/files"
# the rows below are lines: a name with a newline would read as two rows
if [ "$(tr -dc '\n' <"$work/files" | wc -c)" -ne 0 ]; then echo "file size ratchet: a source name holds a newline" >&2; exit 2; fi
(cd "$ROOT" && xargs -0 -r awk '{ lines[FILENAME]++ } END { for (file in lines) print lines[file] "\t" file }') <"$work/files" >"$work/counted"
awk -F'\t' -v limit="$limit" '$1 + 0 > limit + 0' "$work/counted" | sort -t "$(printf '\t')" -k2 >"$work/offenders"
# the path is everything after the first tab: it may hold tabs itself
awk -F'\t' -v limit="$limit" '
  { path = substr($0, index($0, "\t") + 1) }
  FILENAME == ARGV[1] { allowed[path] = $1; next }
  !(path in allowed) { printf "%s: %d lines (limit %d, not in the baseline)\n", path, $1, limit; next }
  $1 + 0 > allowed[path] + 0 { printf "%s: %d lines (baseline %d)\n", path, $1, allowed[path] }
' "$work/allowed" "$work/offenders" >"$work/bad"
over=$(($(wc -l <"$work/offenders")))

case $cmd in
  report)
    awk -F'\t' '{ n = split($2, part, "/"); crate = part[1] == "crates" ? part[2] : "(root)"
                  count[crate]++; if ($1 + 0 > largest[crate]) largest[crate] = $1 + 0 }
                END { for (crate in count) print count[crate] "\t" crate "\t" largest[crate] }' "$work/offenders" |
      sort -t "$(printf '\t')" -k1,1nr -k2,2 |
      awk -F'\t' -v limit="$limit" '{ printf "%-28s %4d files over %d, largest %d\n", $2, $1, limit, $3 }'
    echo "total $over files over $limit (exempt: $exempt )"
    ;;
  update)
    if [ -s "$work/bad" ] && [ "$force" != 1 ]; then
      sed 's/^/refusing to raise: /' "$work/bad"
      exit 1
    fi
    jq -Rn '[inputs | split("\t") | {key: (.[1:] | join("\t")), value: (.[0] | tonumber)}] | from_entries' \
      <"$work/offenders" >"$work/new.json"
    jq -S -a --indent 1 --slurpfile now "$work/new.json" --argjson limit "$limit" \
      '(.exempt // {}) as $exempt | .limit = $limit | .offenders = ($now[0] | with_entries(select(.key as $path | $exempt | has($path) | not)))' \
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
