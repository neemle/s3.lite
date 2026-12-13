#!/usr/bin/env bash
# Ratchet for the rulebook-301 clippy limits and the naming lints (spec e33e3ca3).
#
# Reads the JSON that `cargo clippy --message-format=json` prints (one object per line) and counts violations per
# (module, lint) for the four limit lints, the two naming lints and unused_must_use (scripts/clippy_ratchet.jq). In ratchet
# mode it fails when any count rises above arch/clippy_baseline.json or a new (module, lint) pair appears.
#
#   scripts/dk.sh cargo clippy --workspace --all-targets --message-format=json -- -A clippy::all \
#       -W clippy::too_many_arguments -W clippy::cognitive_complexity \
#       -W clippy::too_many_lines -W clippy::excessive_nesting -W clippy::min_ident_chars \
#       -W clippy::many_single_char_names > .check/clippy.json
#   scripts/clippy_ratchet.sh .check/clippy.json                      check against baseline
#   scripts/clippy_ratchet.sh .check/clippy.json --write-baseline     lower the baseline, never above the current total
#   ... --write-baseline --toolchain-rebase "REASON"                  allow a higher total once: the clippy metric itself
#                                                                     changed; REASON names the toolchain change
# CLIPPY_BASELINE names another baseline file (the tests of this script).
set -euo pipefail
export LC_ALL=C
HERE=$(cd "$(dirname "$0")" && pwd)
BASELINE=${CLIPPY_BASELINE:-$HERE/../arch/clippy_baseline.json}

input='' write=0 rebase=''
while [ $# -gt 0 ]; do
  case $1 in
    --write-baseline) write=1 ;;
    --toolchain-rebase) rebase=${2:?--toolchain-rebase needs a reason}; shift ;;
    -*) echo "unknown option $1" >&2; exit 2 ;;
    *) input=$1 ;;
  esac
  shift
done
[ -n "$input" ] || { echo "usage: $0 <clippy.json> [--write-baseline [--toolchain-rebase REASON]]" >&2; exit 2; }
[ -r "$input" ] || { echo "cannot read $input" >&2; exit 2; }

work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
# a cargo run that finished ends its messages with `build-finished`; an empty or cut off report counts nothing and would pass
# every line that is JSON has to be a message (an object), and the last line the successful end
jq -Rne 'reduce (inputs | select(test("\\S")) | try [fromjson] catch []) as $line ({messages: true, last: null};
    if ($line | length) == 0 then .last = null else .messages = (.messages and ($line[0] | type) == "object") | .last = $line[0] end)
  | .messages and (.last | type) == "object" and .last.reason == "build-finished" and .last.success == true' <"$input" >/dev/null ||
  { echo "$input is not the complete report of a successful cargo run" >&2; exit 2; }
# a byte order mark or a NUL byte would be dropped on the way to jq, and jq reads a lone surrogate as U+FFFD
if [ -f "$BASELINE" ] && { head -c3 "$BASELINE" | LC_ALL=C grep -q $'\xef\xbb\xbf' ||
  [ "$(tr -d '\000' <"$BASELINE" | wc -c)" -ne "$(wc -c <"$BASELINE")" ]; }; then
  echo "$BASELINE has a byte order mark or a NUL byte" >&2; exit 2
fi
if [ -f "$BASELINE" ]; then cp "$BASELINE" "$work/base.json"; else echo '{}' >"$work/base.json"; fi
jq -es 'all(.[] | .. | objects | keys[]; explode | index(65533) == null)' "$work/base.json" >/dev/null ||
  { echo "$BASELINE is not JSON of readable names" >&2; exit 2; }
jq -Rn --argjson base "$(cat "$work/base.json")" -f "$HERE/clippy_ratchet.jq" <"$input" >"$work/result.json"
# q <program>: a jq program over the result, raw output
q() { jq -r "$@" "$work/result.json" | tr -d '\r'; }

excluded=$(q '.excluded')
[ "$excluded" = 0 ] || echo "($excluded diagnostics in build output or out-of-line src/**/tests modules are not counted)"

# "crate<TAB>baseline<TAB>now" rows of both objects, then the totals
crate_table() {
  q 'def crate_of: split("|")[0] | split("/") | if .[0] == "crates" and length > 1 then "\(.[0])/\(.[1])" else "s3lite" end;
     def by_crate: reduce to_entries[] as $e ({}; .[$e.key | crate_of] += $e.value);
     (.base | by_crate) as $b | (.counts | by_crate) as $c
     | (($b + $c) | keys[] | "\(.)\t\($b[.] // 0)\t\($c[.] // 0)"),
       "total\t\([.base[]] | add // 0)\t\([.counts[]] | add // 0)"' |
    awk -F'\t' 'BEGIN { printf "%-26s%9s%7s\n", "crate", "baseline", "now" } { printf "%-26s%9d%7d\n", $1, $2, $3 }'
}

now_total=$(q '[.counts[]] | add // 0')
base_total=$(q '[.base[]] | add // 0')
if [ "$write" = 1 ]; then
  if [ "$(q '.base | length')" != 0 ] && [ "$now_total" -gt "$base_total" ] && [ -z "$rebase" ]; then
    echo "REFUSED: new total $now_total exceeds the baseline total $base_total; the ratchet only moves down"
    crate_table
    exit 1
  fi
  jq -S -a --indent 1 '.counts' "$work/result.json" | tr -d '\r' >"$BASELINE"
  if [ -n "$rebase" ]; then
    echo "toolchain rebase ($rebase); per lint family, baseline -> now:"
    q '. as $r | $r.lints[] as $lint
       | "\($lint)\t\([$r.base | to_entries[] | select(.key | endswith("|" + $lint)) | .value] | add // 0)\t\([$r.counts | to_entries[] | select(.key | endswith("|" + $lint)) | .value] | add // 0)"' |
      awk -F'\t' '{ printf "  %-32s%6d -> %6d\n", $1, $2, $3 }'
  fi
  echo "baseline written: $now_total violations in $(q '.counts | length') module/lint pairs"
  crate_table
  exit 0
fi

q '.base as $b | .counts | to_entries | sort_by(.key)[] | select(.value > ($b[.key] // 0)) | "REGRESSION \(.key): \($b[.key] // 0) -> \(.value)"' >"$work/worse"
cat "$work/worse"
better=$(q '.counts as $c | [.base | to_entries[] | select(($c[.key] // 0) < .value) | .value - ($c[.key] // 0)] | add // 0')
echo "total $now_total (baseline $base_total); improved by $better"
if [ -s "$work/worse" ]; then exit 1; fi
