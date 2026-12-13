#!/usr/bin/env bash
# TEMPORARY (DOS-318): bed-reader, judge.sh and drives.sh against the Python bed on the drives and looks of this run, then
# against broken inputs. Removed once the evidence is in the CI log.
#   run.sh <bed out directory, holding drives/> <bed-reader binary>
set -euo pipefail
OUT=$(cd "$1" && pwd) READER=$(cd "$(dirname "$2")" && pwd)/$(basename "$2")
cd "$(dirname "$0")/../../.."
BED=scripts/compat_bed JUDGE=$PWD/scripts/compat_bed/judge.sh DRIVE_TOOL=$PWD/scripts/compat_bed/drives.sh
KMS='bed-key:MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY='
docker run --rm --network none -v "$PWD/$BED:/bed:ro" -v "$OUT:/out" compat-bed-py python -B /bed/side_by_side/old.py
sudo chmod -R a+rwX "$OUT"
SIDE=$OUT/side TMP=$(mktemp -d)
declare -A SAME=() DIFFERENT=()

# compare <kind> <what> <python file> <shell file>
compare() {
  if cmp -s <(jq -S . "$3") <(jq -S . "$4"); then
    SAME[$1]=$((${SAME[$1]:-0} + 1))
  else
    DIFFERENT[$1]=$((${DIFFERENT[$1]:-0} + 1))
    echo "DIFFERENT $1 $2"
    diff <(jq -S . "$3") <(jq -S . "$4") | head -20 || true
  fi
}
drives() { local d; for d; do printf '%s\n' "$OUT/drives/$d"; done; }
# the reader's answer, or the mark both sides use when they cannot read
reader() { "$READER" "$@" 2>"$TMP/err" || { cat "$TMP/err" >&2; echo '{"failed": true}'; }; }

ids='{"1":"<A>","2":"<B>"}'
while IFS=$'\t' read -r -a line; do
  kind=${line[0]} file=$SIDE/${line[1]}
  case $kind in
    structure) reader structure "$OUT/drives/${line[2]}" >"$TMP/new" ;;
    record)
      mapfile -t list < <(drives "${line[@]:3}")
      reader record "${line[2]}" "$KMS" "${list[@]}" >"$TMP/record"
      if [ "$(jq -c . "$TMP/record")" = '{"failed":true}' ]; then
        cp "$TMP/record" "$TMP/new"
      else
        jq -n -L "$BED" --slurpfile r "$TMP/record" --argjson ids "$ids" \
          'include "bed"; $r[0] | {comparable: comparable, document: document($ids)}' >"$TMP/new"
      fi ;;
    changes)
      : >"$TMP/empty"
      mapfile -t list < <(drives "${line[@]:2}")
      "$DRIVE_TOOL" files "${list[@]}" >"$TMP/files"
      "$DRIVE_TOOL" changes "$TMP/empty" "$TMP/files" >"$TMP/new" ;;
    damage)
      mapfile -t list < <(drives "${line[@]:2}")
      { "$DRIVE_TOOL" damage "${list[@]}" || true; } | jq -R . | jq -s . >"$TMP/new" ;;
    look)
      jq -n -L "$BED" --arg reader "${line[2]}" --arg seen "${line[3]}" --slurpfile a "$OUT/${line[4]}" \
        --slurpfile b "$OUT/${line[5]}" 'include "bed"; [differences($a[0]; $b[0]; "")]
          | {differences: ., unexpected: unexpected($reader; $seen)}' >"$TMP/new" ;;
    site)
      mapfile -t list < <(drives "${line[@]:4}")
      "$READER" record config/site-replication/state.json "$KMS" "${list[@]}" | jq -r .text >"$TMP/state.json"
      { "$JUDGE" site "$TMP/state.json" "${line[2]}" "${line[3]}" true || true; } | jq length >"$TMP/new" ;;
    tier)
      mapfile -t list < <(drives "${line[@]:5}")
      "$READER" record config/tier-config.bin "$KMS" "${list[@]}" >"$TMP/record"
      { "$JUDGE" tier "$TMP/record" "${line[2]}" "${line[3]}" "${line[4]}" || true; } | jq length >"$TMP/new" ;;
    judged)
      jq -n -L "$BED" --slurpfile a "$OUT/${line[2]}" --slurpfile b "$OUT/${line[3]}" 'include "bed";
        [structure_differences($a[0]; $b[0]; "")] | {differences: ., unexplained: unexplained}' >"$TMP/new" ;;
  esac
  compare "$kind" "${line[*]:1}" "$file" "$TMP/new"
done <"$SIDE/manifest.tsv"

status=0
echo "=== side by side with the Python bed, same drives and looks"
for kind in structure record changes damage look judged site tier; do
  echo "$kind: ${SAME[$kind]:-0} same, ${DIFFERENT[$kind]:-0} different"
  [ -z "${DIFFERENT[$kind]:-}" ] || status=1
  [ -n "${SAME[$kind]:-}" ] || { echo "$kind: nothing compared"; status=1; }
done
echo "records: $(grep -l '"hex"' "$SIDE"/record-*.json | wc -l) with content, $(grep -l '"sealed": true' "$SIDE"/record-*.json | wc -l) sealed and opened"

echo "=== broken inputs have to fail"
# broken <what> <expected exit code> <command...>
broken() {
  local what=$1 want=$2 code=0
  shift 2
  "$@" >"$TMP/out" 2>&1 || code=$?
  if [ "$code" = "$want" ]; then echo "BROKEN $what: exit $code: $(head -c 200 "$TMP/out")"
  else echo "NOT CAUGHT $what: exit $code, expected $want"; status=1; fi
}
case_dir=$(ls -d "$OUT"/*-original-first | head -1)
root=$OUT/drives/$(basename "$case_dir" -first)
cp -a "$root" "$TMP/copy"
sealed=$(grep -l '"sealed": true' "$SIDE"/record-*.json | head -1 || true)
relative=$(grep -F "$(basename "${sealed:-none}")" "$SIDE/manifest.tsv" | cut -f3 || true)

# a system record stored under another name: its form and the look at the drive differ
"$READER" structure "$TMP/copy/d1" >"$TMP/whole.json"
setting=$TMP/copy/d1/.minio.sys/format.json
format=$TMP/copy/d1/.minio.sys/config/config.json/xl.meta
sed -i 's/"version"/"versiom"/' "$setting"
"$READER" structure "$TMP/copy/d1" >"$TMP/renamed.json"
broken "a renamed name in a stored document" 1 "$JUDGE" structure "$TMP/whole.json" "$TMP/renamed.json"
# a cut off xl.meta
truncate -s 20 "$format"
"$READER" structure "$TMP/copy/d1" >"$TMP/cut.json"
broken "a cut off xl.meta" 1 "$JUDGE" structure "$TMP/whole.json" "$TMP/cut.json"
broken "a drive that is not there" 2 "$READER" structure "$TMP/nowhere"
if [ -n "$relative" ]; then
  wrong='bed-key:ZmVkY2JhOTg3NjU0MzIxMGZlZGNiYTk4NzY1NDMyMTA='
  "$READER" record "$relative" "$wrong" "$root"/d[0-9]* >"$TMP/wrong.json"
  printf '{"original":{"k":%s},"ours":{"k":%s}}' "$(cat "$TMP/wrong.json")" "$(cat "$TMP/wrong.json")" >"$TMP/writers.json"
  broken "a sealed record under the wrong key ($relative)" 1 "$JUDGE" writers "$TMP/writers.json" k
fi
# the stored tier configuration against an account that was never set
"$READER" record config/tier-config.bin "$KMS" "$root"/d[0-9]* >"$TMP/tier.json"
broken "a tier account that is not stored" 1 "$JUDGE" tier "$TMP/tier.json" "$(jq .sealed "$TMP/tier.json")" BEDTIERKEYZ999
# a look in which one body changed
look=$case_dir/1-write.json
jq '(.buckets.plain.versions | keys[0]) as $k | .buckets.plain.versions[$k].body = [0, "0"]' "$look" >"$TMP/look.json"
broken "a changed body in a look" 1 "$JUDGE" look ours 2-takeover "$look" "$TMP/look.json"
"$DRIVE_TOOL" plant "$TMP/copy/d1"
printf x >>"$TMP/copy/d1/.minio.sys/bed-feature/records.msgp"
broken "a changed planted record" 1 "$DRIVE_TOOL" damage "$TMP/copy/d1"
exit $status
