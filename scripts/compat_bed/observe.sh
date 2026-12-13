# Everything a client can see of the data on a server, as JSON keyed by name (not by position).
# Sourced after client.sh, payload.sh and admin.sh. $ENDPOINT is the server, $CTX what the writers left to look for.

OBSERVE_JOBS=${OBSERVE_JOBS:-8}
OBSERVE_GROUPS=${OBSERVE_GROUPS:-4} # buckets and identities side by side

# body <work directory> <credentials> <bucket> <key> <size> [options...]: length, digest and ranges of an object; a range
# must equal the same slice of the full body
body() {
  local work=$1 credentials=$2 bucket=$3 key=$4 size=$5 answer length range first last from count out ranges=()
  shift 5
  answer=$(read_back get-object "$ENDPOINT" "$credentials" "$bucket" "$key" "$work/body" "$@") || return
  [ "$(error_of "$answer")" = ok ] || { printf '%s\n' "$answer"; return; }
  length=$(wc -c <"$work/body")
  out=$(jq -cn --argjson len "$length" --arg sha "$(sha256sum <"$work/body" | cut -c1-24)" '{$len, sha256: $sha}') || return
  if [ "$size" -gt 20 ]; then ranges=(bytes=5-15 bytes=-7); fi
  if [ "$size" -gt 200000 ]; then ranges+=(bytes=65530-65545 "bytes=$((size - 100000))-$((size - 99900))"); fi
  if [ "$size" -gt $((9 * MIB)) ]; then
    ranges+=("bytes=$((5 * MIB - 5))-$((5 * MIB + 5))" "bytes=$((9 * MIB - 3))-$((9 * MIB + 3))")
  fi
  for range in "${ranges[@]}"; do
    answer=$(read_back get-object "$ENDPOINT" "$credentials" "$bucket" "$key" "$work/range" --range "$range" "$@") || return
    if [ "$(error_of "$answer")" = ok ]; then
      first=${range#bytes=}
      last=${first#*-}
      first=${first%-*}
      if [ -z "$first" ]; then from=$((length > last ? length - last : 0)) count=$last
      else from=$first count=$((last - first + 1)); fi
      if [ "$(tail -c +$((from + 1)) "$work/body" | head -c "$count" | sha256sum)" = "$(sha256sum <"$work/range")" ]; then
        answer='"ok"'
      else
        answer='"WRONG BYTES"'
      fi
    fi
    out=$(jq -c --arg range "$range" --argjson got "$answer" '.[$range] = $got' <<<"$out") || return
  done
  printf '%s\n' "$out"
}

# one_version <bucket> <listed entry as JSON with "marker"> <with object lock: 0|1>: {"key": "<key> @ <version>", value}
one_version() {
  local bucket=$1 x=$2 lock=$3 work key id size etag marker sse ssec=() head data tags retention=null hold=null parts=null n part
  work=$(mktemp -d)
  { read -r marker; read -r size; read -r etag; IFS= read -r id; IFS= read -r key; } < <(
    jq -r '.marker, (.Size // 0), (.ETag // ""), .VersionId, .Key' <<<"$x")
  if [ "$marker" = true ]; then
    jq -c '{key: "\(.Key) @ \(.VersionId)", value: {latest: (.IsLatest == "true"), marker: true,
      listed: {ETag, Size: (.Size | if . == null then . else tonumber end), LastModified, StorageClass}}}' <<<"$x" || return
    discard "$work"
    return
  fi
  sse=$(ssec_key_of "$key")
  [ -z "$sse" ] || ssec=(--sse-customer-algorithm AES256 --sse-customer-key "$sse")
  head=$(head_object "$ENDPOINT" "$ROOT" "$bucket" "$key" --checksum-mode ENABLED --version-id "$id" "${ssec[@]}") || return
  data=$(body "$work" "$ROOT" "$bucket" "$key" "$size" --version-id "$id" "${ssec[@]}") || return
  XML_HEADERS=()
  tags=$(read_xml "$ENDPOINT" "$ROOT" "/$bucket/$(url_path "$key")?tagging&versionId=$(url_value "$id")" \
    'xml | [(.TagSet | objects | .Tag) | list[] | {key: .Key, value: .Value}] | from_entries' \
    get-object-tagging --bucket "$bucket" --key "$key" --version-id "$id") || return
  if [ "$lock" = 1 ]; then
    retention=$(read_xml "$ENDPOINT" "$ROOT" "/$bucket/$(url_path "$key")?retention&versionId=$(url_value "$id")" xml \
      get-object-retention --bucket "$bucket" --key "$key" --version-id "$id") || return
    hold=$(read_xml "$ENDPOINT" "$ROOT" "/$bucket/$(url_path "$key")?legal-hold&versionId=$(url_value "$id")" xml \
      get-object-legal-hold --bucket "$bucket" --key "$key" --version-id "$id") || return
  fi
  case $etag in
    *-*)
      parts='{}'
      for n in 1 2 3; do
        part=$(head_object "$ENDPOINT" "$ROOT" "$bucket" "$key" --part-number "$n" --version-id "$id" "${ssec[@]}") || return
        parts=$(jq -c --arg n "$n" --argjson part "$part" \
          '.[$n] = ($part | if has("error") then . else {len: .ContentLength, count: .PartsCount} end)' <<<"$parts") || return
      done ;;
  esac
  printf '%s\n' "$x" "$head" "$data" "$tags" "$retention" "$hold" "$parts" | jq -cs --argjson lock "$lock" '
    . as [$x, $head, $body, $tags, $retention, $hold, $parts]
    | {key: "\($x.Key) @ \($x.VersionId)", value: ({latest: ($x.IsLatest == "true"), marker: false,
        listed: ($x | {ETag, Size: (.Size | if . == null then . else tonumber end), LastModified, StorageClass}),
        head: $head, body: $body, tags: $tags}
      + (if $lock == 1 then {retention: $retention, legal_hold: $hold} else {} end)
      + (if $parts == null then {} else {parts: $parts} end))}' || return
  discard "$work"
}

# all_versions <bucket> <file>: every entry of the paged version listing into the file, one a line; prints the error that
# ended the listing, if any
all_versions() {
  local bucket=$1 file=$2 key_marker= id_marker= query options page i
  : >"$file"
  XML_HEADERS=()
  for ((i = 0; i < 500; i++)); do
    query="/$bucket?versions&max-keys=7&encoding-type=url" options=(--max-keys 7 --no-paginate)
    if [ -n "$key_marker" ]; then
      query+="&key-marker=$(url_value "$key_marker")" options+=(--key-marker "$key_marker")
      if [ -n "$id_marker" ]; then
        query+="&version-id-marker=$(url_value "$id_marker")" options+=(--version-id-marker "$id_marker")
      fi
    fi
    page=$(read_xml "$ENDPOINT" "$ROOT" "$query" 'xml | {entries: ([(.Version | list[] | listed_entry(false)), (.DeleteMarker | list[] | listed_entry(true))]),
        truncated: (.IsTruncated == "true"), key: (.NextKeyMarker | if . == null then "" else urldecode end),
        id: (.NextVersionIdMarker // "")}' list-object-versions --bucket "$bucket" "${options[@]}") || return
    [ "$(error_of "$page")" = ok ] || { printf '%s\n' "$page"; return; }
    jq -c '.entries[]' <<<"$page" >>"$file"
    [ "$(jq -r .truncated <<<"$page")" = true ] || return 0
    key_marker=$(jq -r .key <<<"$page")
    id_marker=$(jq -r .id <<<"$page")
  done
  echo '{"error":"the version listing does not end"}'
}

# the settings of a bucket: name, query, operation, filter
settings_reads() {
  cat <<'EOF'
versioning versioning get-bucket-versioning xml
lifecycle lifecycle get-bucket-lifecycle-configuration xml
policy policy get-bucket-policy fromjson
encryption encryption get-bucket-encryption xml
tagging tagging get-bucket-tagging xml
object_lock object-lock get-object-lock-configuration xml
cors cors get-bucket-cors xml | if type == "object" and has("CORSRule") then {CORSRules: (.CORSRule | list)} else . end
location location get-bucket-location xml
notification notification get-bucket-notification-configuration xml
replication replication get-bucket-replication xml
EOF
}

settings() {
  local bucket=$1 name query operation filter answer out='{}'
  XML_HEADERS=()
  while read -r name query operation filter; do
    answer=$(read_xml "$ENDPOINT" "$ROOT" "/$bucket?$query" "$filter" "$operation" --bucket "$bucket" </dev/null) || return
    out=$(jq -c --arg name "$name" --argjson answer "$answer" '.[$name] = $answer' <<<"$out") || return
  done < <(settings_reads)
  printf '%s\n' "$out"
}

# wait_all <pid>...: fails when one of them failed
wait_all() {
  local pid failed=0
  for pid; do wait "$pid" || failed=1; done
  return $failed
}

# bucket_view <bucket> <work directory>: settings, versions and listings of one bucket
bucket_view() {
  local bucket=$1 work=$2 error lock=0 x n=0 pids=() listed delimited
  [ "$bucket" != lock ] || lock=1
  mkdir -p "$work/versions"
  settings "$bucket" >"$work/settings" || return
  error=$(all_versions "$bucket" "$work/listed") || return
  while IFS= read -r x; do
    n=$((n + 1))
    one_version "$bucket" "$x" "$lock" >"$work/versions/$n" </dev/null &
    pids+=($!)
    if [ ${#pids[@]} -ge "$OBSERVE_JOBS" ]; then wait_all "${pids[@]}" || return; pids=(); fi
  done <"$work/listed"
  wait_all "${pids[@]}" || return
  XML_HEADERS=()
  listed=$(read_xml "$ENDPOINT" "$ROOT" "/$bucket?list-type=2&encoding-type=url" \
    'xml | [.Contents | list[] | .Key | urldecode]' list-objects-v2 --bucket "$bucket" --no-paginate) || return
  delimited=$(read_xml "$ENDPOINT" "$ROOT" "/$bucket?delimiter=%2F&encoding-type=url" \
    'xml | {keys: [.Contents | list[] | .Key | urldecode], prefixes: [.CommonPrefixes | list[] | .Prefix | urldecode]}' \
    list-objects --bucket "$bucket" --delimiter / --no-paginate) || return
  find "$work/versions" -type f -exec cat {} + | jq -cs from_entries >"$work/entries" || return
  jq -cn --slurpfile settings "$work/settings" --slurpfile versions "$work/entries" --argjson error "${error:-null}" \
    --argjson listed "$listed" --argjson delimited "$delimited" \
    '{settings: $settings[0], versions: $versions[0], list: $listed, list_delimited: $delimited}
     + (if $error == null then {} else {list_error: $error} end)'
}

# one_bucket <bucket> <work directory> <file>: {"key": bucket, value}
one_bucket() {
  bucket_view "$1" "$2" >"$3.view" || return
  jq -c --arg key "$1" '{$key, value: .}' "$3.view" >"$3"
}

# s3_view <work directory>: {"buckets": .., "uploads": ..}
s3_view() {
  local work=$1 top bucket n=0 name sse options headers parts listed pids=()
  mkdir -p "$work/buckets" "$work/uploads"
  XML_HEADERS=()
  top=$(read_xml "$ENDPOINT" "$ROOT" / \
    'xml | [(.Buckets | objects | .Bucket) | list[] | .Name] | sort' list-buckets) || return
  while IFS= read -r bucket; do
    n=$((n + 1))
    one_bucket "$bucket" "$work/b$n" "$work/buckets/$n" </dev/null &
    pids+=($!)
    if [ ${#pids[@]} -ge "$OBSERVE_GROUPS" ]; then wait_all "${pids[@]}" || return; pids=(); fi
  done < <(jq -r 'if type == "array" then .[] else empty end' <<<"$top")
  wait_all "${pids[@]}" || return
  [ ! -f "$CTX/open" ] || while IFS= read -r name; do
    upload_of "$name" || continue
    options=() headers=()
    sse=$(ssec_key_of "$U_KEY")
    if [ -n "$sse" ]; then
      options=(--sse-customer-algorithm AES256 --sse-customer-key "$sse")
      ssec_headers "$sse"
      headers=("${HEADERS[@]}")
    fi
    XML_HEADERS=("${headers[@]}")
    parts=$(read_xml "$ENDPOINT" "$ROOT" "/$U_BUCKET/$(url_path "$U_KEY")?uploadId=$(url_value "$U_ID")" \
      'xml | [.Part | list[] | {key: .PartNumber, value: [.ETag, (.Size | tonumber)]}] | from_entries' \
      list-parts --bucket "$U_BUCKET" --key "$U_KEY" --upload-id "$U_ID" "${options[@]}" --no-paginate </dev/null) || return
    XML_HEADERS=()
    listed=$(read_xml "$ENDPOINT" "$ROOT" "/$U_BUCKET?uploads&prefix=$(url_value "$U_KEY")" \
      "xml | [.Upload | list[] | .UploadId == $(jq -cn --arg id "$U_ID" '$id')] | sort" \
      list-multipart-uploads --bucket "$U_BUCKET" --prefix "$U_KEY" --no-paginate </dev/null) || return
    jq -cn --arg key "$name" --argjson parts "$parts" --argjson listed "$listed" '{$key, value: {$parts, $listed}}' \
      >"$work/uploads/$name" || return
  done < <(sort -u "$CTX/open")
  jq -cn --slurpfile buckets <(find "$work/buckets" -type f ! -name '*.view' -exec cat {} +) \
    --slurpfile uploads <(find "$work/uploads" -type f -exec cat {} +) \
    '{buckets: ($buckets | from_entries), uploads: ($uploads | from_entries)}'
}

# status_of <answer>: the HTTP status of a read
status_of() { jq -r 'if has("error") then (.error | split("/") | last | tonumber? // .) else 200 end' <<<"$1"; }

# one_identity <label> <credentials> <work directory> <file>: {"key": label, value}
one_identity() {
  local label=$1 cred=$2 work=$3 names get put get_cfg answer key id
  XML_HEADERS=()
  names=$(read_xml "$ENDPOINT" "$cred" / 'xml | [(.Buckets | objects | .Bucket) | list[] | .Name] | sort' list-buckets) || return
  names=$(jq -c 'if type == "object" then .error else . end' <<<"$names") || return
  get=$(read_back get-object "$ENDPOINT" "$cred" plain meta "$work/get") || return
  put=$(api "$ENDPOINT" "$cred" s3api put-object --bucket cfg --key "probe/$label" --body "$(literal x)") || return
  get_cfg=$(read_back get-object "$ENDPOINT" "$cred" cfg private "$work/get_cfg") || return
  if [ "$(error_of "$put")" = ok ]; then # leave no trace in the compared data
    answer=$(api "$ENDPOINT" "$ROOT" s3api list-object-versions --bucket cfg --prefix "probe/$label") || return
    while IFS=$'\t' read -r key id; do
      api "$ENDPOINT" "$ROOT" s3api delete-object --bucket cfg --key "$key" --version-id "$id" >/dev/null || return
    done < <(jq -r '(.Versions // []) + (.DeleteMarkers // []) | .[] | "\(.Key)\t\(.VersionId)"' <<<"$answer")
  fi
  jq -cn --arg key "$label" --argjson list_buckets "$names" --arg get "$(error_of "$get")" \
    --arg put "$(error_of "$put")" --arg get_cfg "$(error_of "$get_cfg")" \
    '{$key, value: {$list_buckets, $get, $put, $get_cfg}}' >"$4"
}

# credentials_view <work directory>: what every identity created during the run may do: behaviour, not admin answers
credentials_view() {
  local work=$1 label cred n=0 answer out path pids=()
  mkdir -p "$work/identities"
  [ -f "$CTX/creds" ] || : >"$CTX/creds"
  while IFS=$'\t' read -r label cred; do
    n=$((n + 1))
    mkdir -p "$work/i$n"
    one_identity "$label" "$cred" "$work/i$n" "$work/identities/$n" </dev/null &
    pids+=($!)
    if [ ${#pids[@]} -ge "$OBSERVE_GROUPS" ]; then wait_all "${pids[@]}" || return; pids=(); fi
  done < <(awk -F'\t' '{ last[$1] = $0 } END { for (label in last) print last[label] }' "$CTX/creds" | sort)
  wait_all "${pids[@]}" || return
  out=$(find "$work/identities" -type f -exec cat {} + | jq -cs from_entries) || return
  XML_HEADERS=()
  for path in /cfg/public/hello /cfg/private; do
    answer=$(read_back get-object "$ENDPOINT" anonymous cfg "${path#/cfg/}" "$work/probe") || return
    out=$(jq -c --arg key "anonymous $path" --argjson status "$(status_of "$answer")" '.[$key] = $status' <<<"$out") || return
  done
  printf '%s\n' "$out"
}

# observe <file> <with the admin view: 0|1>
observe() {
  local file=$1 work identities
  work=$(mktemp -d)
  identities=$(credentials_view "$work") || return
  s3_view "$work" >"$work/s3" || return
  if [ "$2" = 1 ]; then admin_dump >"$work/admin" || return; else echo '{}' >"$work/admin"; fi
  jq -S -n --argjson identities "$identities" --slurpfile s3 "$work/s3" --slurpfile admin "$work/admin" \
    '{$identities} + $s3[0] + {admin: $admin[0]}' >"$file" || return
  find "$work" -type f -delete
  find "$work" -depth -type d -empty -delete
}
