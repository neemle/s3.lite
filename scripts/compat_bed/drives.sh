#!/usr/bin/env bash
# The drives themselves, for the compatibility bed: what a turn changed, and records of a feature neither server has,
# which both have to leave alone.
#
#   drives.sh files <drive>...                 "d<n>/<path><TAB><digest>" of every file
#   drives.sh changes <files before> <after>   what was added, removed or rewritten (volatile bookkeeping left out)
#   drives.sh plant <drive>...                 writes the planted records
#   drives.sh damage <drive>...                lists planted records that are gone or changed; exit 1 when any
set -euo pipefail
shopt -s inherit_errexit
export LC_ALL=C
PLANTED=(.minio.sys/config/bed-feature/state.json .minio.sys/buckets/plain/bed-feature.bin .minio.sys/bed-feature/records.msgp)

die() { echo "drives.sh: $1" >&2; exit 2; }
content() { printf '{"feature":"unknown to both","drive":%d}' "$1"; }

files() {
  local n=0 drive odd
  for drive; do
    n=$((n + 1))
    [ -d "$drive" ] || die "no drive $drive"
    # a listing is lines of "name<TAB>digest": a name it cannot hold would hide a change of its file
    odd=$(cd "$drive" && find . -name $'*[\t\n\\\\]*' -print -quit) || die "cannot search $drive"
    [ -z "$odd" ] || die "a name with a tab, a line break or a backslash under $drive"
    (cd "$drive" && find . -print0) | iconv -f utf-8 -t utf-8 >/dev/null 2>&1 || die "a name that is not UTF-8 under $drive"
    (cd "$drive" && find . -type f -print0 | xargs -0 -r sha256sum) | awk -v n="$n" \
      '{ path = substr($0, 67); sub(/^\.\//, "", path); printf "d%d/%s\t%s\n", n, path, substr($1, 1, 16) }'
  done | sort
}

changes() {
  [ -f "$1" ] && [ -f "$2" ] || die "changes <files before> <files after>"
  iconv -f utf-8 -t utf-8 "$1" "$2" >/dev/null 2>&1 || die "a listing is not UTF-8"
  jq -n --rawfile before "$1" --rawfile after "$2" '
    def listing: split("\n") | map(select(. != "") | split("\t")
      | if length == 2 then {key: .[0], value: .[1]} else error("not a line of a listing") end) | from_entries;
    def volatile: test("/(tmp|\\.trash)/|\\.usage|\\.tracker|\\.bloomcycle|background-ops|\\.heal|data-usage|scanner|"
      + "\\.metacache|ilm-stats|replication/|\\.minio\\.sys/buckets/\\.");
    def generic: gsub("[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}(x[0-9]+)?"; "<uuid>")
      | gsub("(?<=/)[0-9a-f]{64}(?=/|$)"; "<hex>") | gsub("(?<=/)[A-Za-z0-9_-]{40,}(?=/|$)"; "<id>");
    ($before | listing) as $a | ($after | listing) as $b
    | reduce (($a | keys) + ($b | keys) | unique)[] as $path ({};
        if ("/" + $path | volatile) or $a[$path] == $b[$path] then .
        else .[$path | generic] = (if $a[$path] == null then "added" elif $b[$path] == null then "removed"
          else "rewritten" end) end)' || die "cannot compare the listings"
}

plant() {
  local n=0 drive path
  for drive; do
    n=$((n + 1))
    for path in "${PLANTED[@]}"; do
      mkdir -p "$(dirname "$drive/$path")"
      content "$n" >"$drive/$path"
    done
  done
}

damage() {
  local n=0 drive path found=0 planted there
  for drive; do
    n=$((n + 1))
    for path in "${PLANTED[@]}"; do
      # digests, not cmp: the image of the bed has none. Exit 1 means damage, so a digest that fails ends with 2
      planted=$(content "$n" | sha256sum) || die "cannot take a digest"
      there=gone
      if [ -f "$drive/$path" ]; then
        there=$(sha256sum <"$drive/$path") || die "cannot take the digest of $drive/$path"
      fi
      if [ "$planted" != "$there" ]; then
        echo "d$n/$path"
        found=1
      fi
    done
  done
  return $found
}

command=${1:-}
shift || true
case $command in
  files) [ $# -ge 1 ] || die "files <drive>..."; files "$@" ;;
  plant) [ $# -ge 1 ] || die "plant <drive>..."; plant "$@" ;;
  damage) [ $# -ge 1 ] || die "damage <drive>..."; damage "$@" ;;
  changes) [ $# = 2 ] || die "changes <before> <after>"; changes "$@" ;;
  *) die "unknown command '$command'" ;;
esac
