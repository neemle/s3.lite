#!/usr/bin/env bash
# TEMPORARY (DOS-318): what the SDK bed (first directory) and the CLI bed (second) found on the same build. Version ids,
# times and the payload bytes differ between two runs; everything else of what each bed saw and judged has to be equal.
set -euo pipefail
export LC_ALL=C.UTF-8
old=$1 new=$2 failed=0 compared=0

ids='def ids: gsub("[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}(x[0-9]+)?"; "<uuid>");'

observation="$ids"'
  def entry: {latest, marker,
    head: (.head // null | if . == null then . else del(.VersionId, .LastModified, .ETag)
      | with_entries(if .key | startswith("Checksum") and . != "ChecksumType" then .value = "<sum>" else . end)
      | if .ObjectLockMode == "GOVERNANCE" then del(.ObjectLockRetainUntilDate) else . end end),
    body: (.body // null | if . == null then . else del(.sha256) end), tags,
    retention: (.retention // null | if . == null then . else (.Retention.Mode // .Mode // .error) end),
    legal_hold: (.legal_hold // null | if . == null then . else (.LegalHold.Status // .Status // .error) end),
    parts: (.parts // null)};
  {identities, admin,
   buckets: (.buckets | with_entries(.value |= {
     settings: (.settings | with_entries(.value |= (if type == "object" and has("error") then .error else "answered" end))),
     versions: ([.versions | to_entries[] | {key: (.key | sub(" @ .*"; "")), value: (.value | entry)}] | sort_by(.key, (.value | tojson))),
     list, list_delimited, list_error})),
   uploads: (.uploads | with_entries(.value |= {
     parts: (.parts | if has("error") then . else with_entries(.value = .value[1]) end), listed}))}'

report="$ids"'
  .steps | with_entries(
    if .key | endswith("/stop") then .value |= {exit, panics}
    elif .key | contains("differences") then .value |= (map([(.[-3] | ids)]) | sort)
    elif .key | contains("operations refused") then .value |= with_entries(if .key | startswith("admin/") then .value = "refused" else . end)
    else . end)'

same() {
  local what=$1 filter=$2 a=$3 b=$4
  compared=$((compared + 1))
  if ! out=$(diff <(jq -S "$filter" "$a") <(jq -S "$filter" "$b")); then
    failed=1
    echo "DIFFERS: $what"
    head -n 40 <<<"$out"
  fi
}

for dir in "$old"/*-first; do
  name=${dir##*/}
  for look in 1-write 1-control 2-takeover 3-continue 4-handback 4-after-writes 5-again; do
    same "$name $look" "$observation" "$dir/$look.json" "$new/$name/$look.json"
  done
  same "$name report" "$report" "$dir/report.json" "$new/$name/report.json"
  for record in 1-write 3-continue 4-handback; do
    same "$name tier record $record" . "$dir/records-$record.json" "$new/$name/records-$record.json"
  done
  same "$name site replication" 'keys' "$dir/site.json" "$new/$name/site.json"
done
for diff_file in "$old"/*-structure-diff.json; do
  same "${diff_file##*/}" "$ids"' map(.[0] | ids) | sort' "$diff_file" "$new/${diff_file##*/}"
done
echo "side by side: $compared comparisons, $([ $failed = 0 ] && echo all equal || echo SOME DIFFER)"
[ "$compared" -gt 0 ] && [ $failed = 0 ]
