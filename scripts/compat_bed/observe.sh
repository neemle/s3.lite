# Everything a client can see of the data on a server, as JSON keyed by name (not by position).
# Sourced after client.sh, payload.sh and admin.sh. $ENDPOINT is the server, $CTX what the writers left to look for.

OBSERVE_JOBS=${OBSERVE_JOBS:-8}
OBSERVE_GROUPS=${OBSERVE_GROUPS:-4} # buckets and identities side by side

# body <work directory> <credentials> <bucket> <key> <size> [options...]: length, digest and ranges of an object; a range
# must equal the same slice of the full body
body() {
  local work=$1 credentials=$2 bucket=$3 key=$4 size=$5 answer length whole want got range first last from count
  local ranges=() said=() READ OUTCOME SCRATCH=$1 SCRATCH_OF=$BASHPID
  shift 5
  reading get-object "$ENDPOINT" "$credentials" "$bucket" "$key" "$work/body" "$@"
  outcome "$READ"
  [ "$OUTCOME" = ok ] || { printf '%s\n' "$READ"; return 0; }
  length=$(wc -c <"$work/body")
  whole=$(digest "$work/body")
  if [ "$size" -gt 20 ]; then ranges=(bytes=5-15 bytes=-7); fi
  if [ "$size" -gt 200000 ]; then ranges+=(bytes=65530-65545 "bytes=$((size - 100000))-$((size - 99900))"); fi
  if [ "$size" -gt $((9 * MIB)) ]; then
    ranges+=("bytes=$((5 * MIB - 5))-$((5 * MIB + 5))" "bytes=$((9 * MIB - 3))-$((9 * MIB + 3))")
  fi
  for range in "${ranges[@]}"; do
    reading get-object "$ENDPOINT" "$credentials" "$bucket" "$key" "$work/range" --range "$range" "$@"
    answer=$READ
    outcome "$answer"
    if [ "$OUTCOME" = ok ]; then
      first=${range#bytes=}
      last=${first#*-}
      first=${first%-*}
      if [ -z "$first" ]; then from=$((length > last ? length - last : 0)) count=$last
      else from=$first count=$((last - first + 1)); fi
      # head first: a reader that leaves early would fail the writer of a pipe
      want=$(head -c $((from + count)) "$work/body" | tail -c +$((from + 1)) | digest)
      got=$(digest "$work/range")
      if [ "$want" = "$got" ]; then answer='"ok"'; else answer='"WRONG BYTES"'; fi
    fi
    said+=("$range" "$answer")
  done
  # all of it put together at once: ranges and what each said, in turn
  jq -cn --argjson len "$length" --arg sha "${whole:0:24}" 'reduce range(0; $ARGS.positional | length; 2) as $i
    ({$len, sha256: $sha}; .[$ARGS.positional[$i]] = ($ARGS.positional[$i + 1] | fromjson))' --args "${said[@]}"
}
  local work=$1 credentials=$2 bucket=$3 key=$4 size=$5 answer error length whole want got range first last from count out
  local ranges=()
  shift 5
  answer=$(read_back get-object "$ENDPOINT" "$credentials" "$bucket" "$key" "$work/body" "$@")
  error=$(error_of "$answer")
  [ "$error" = ok ] || { printf '%s\n' "$answer"; return 0; }
  length=$(wc -c <"$work/body")
  whole=$(digest "$work/body")
  out=$(jq -cn --argjson len "$length" --arg sha "${whole:0:24}" '{$len, sha256: $sha}')
  if [ "$size" -gt 20 ]; then ranges=(bytes=5-15 bytes=-7); fi
  if [ "$size" -gt 200000 ]; then ranges+=(bytes=65530-65545 "bytes=$((size - 100000))-$((size - 99900))"); fi
  if [ "$size" -gt $((9 * MIB)) ]; then
    ranges+=("bytes=$((5 * MIB - 5))-$((5 * MIB + 5))" "bytes=$((9 * MIB - 3))-$((9 * MIB + 3))")
  fi
  for range in "${ranges[@]}"; do
    answer=$(read_back get-object "$ENDPOINT" "$credentials" "$bucket" "$key" "$work/range" --range "$range" "$@")
    error=$(error_of "$answer")
    if [ "$error" = ok ]; then
      first=${range#bytes=}
      last=${first#*-}
      first=${first%-*}
      if [ -z "$first" ]; then from=$((length > last ? length - last : 0)) count=$last
      else from=$first count=$((last - first + 1)); fi
      # head first: a reader that leaves early would fail the writer of a pipe
      want=$(head -c $((from + count)) "$work/body" | tail -c +$((from + 1)) | digest)
      got=$(digest "$work/range")
      if [ "$want" = "$got" ]; then answer='"ok"'; else answer='"WRONG BYTES"'; fi
    fi
    out=$(jq -c --arg range "$range" --argjson got "$answer" '.[$range] = $got' <<<"$out")
  done
  printf '%s\n' "$out"

# one_version <bucket> <listed entry as JSON with "marker"> <with object lock: 0|1>: {"key": "<key> @ <version>", value}
one_version() {
  local bucket=$1 x=$2 lock=$3 work key id size etag marker fields sse ssec=() head data tags retention=null hold=null
  local parts=null n part path version READ ENCODED SCRATCH SCRATCH_OF
  work=$(mktemp -d)
  SCRATCH=$work SCRATCH_OF=$BASHPID
  fields=$(jq -r '.marker, (.Size // 0), (.ETag // ""), .VersionId, .Key' <<<"$x")
  { read -r marker; read -r size; read -r etag; IFS= read -r id; IFS= read -r key; } <<<"$fields"
  if [ "$marker" = true ]; then
    jq -c '{key: "\(.Key) @ \(.VersionId)", value: {latest: (.IsLatest == "true"), marker: true,
      listed: {ETag, Size: (.Size | if . == null then . else tonumber end), LastModified, StorageClass}}}' <<<"$x"
    discard "$work"
    return 0
  fi
  sse=$(ssec_key_of "$key")
  [ -z "$sse" ] || ssec=(--sse-customer-algorithm AES256 --sse-customer-key "$sse")
  head_into "$ENDPOINT" "$ROOT" "$bucket" "$key" --checksum-mode ENABLED --version-id "$id" "${ssec[@]}"
  head=$READ
  data=$(body "$work" "$ROOT" "$bucket" "$key" "$size" --version-id "$id" "${ssec[@]}")
  XML_HEADERS=()
  encoded "$key" 1
  path=/$bucket/$ENCODED
  encoded "$id" 0
  version=versionId=$ENCODED
  xml_reading "$ENDPOINT" "$ROOT" "$path?tagging&$version" \
    'xml | [(.TagSet | section | .Tag) | list[] | {key: (.Key | required), value: (.Value | text)}] | from_entries' \
    get-object-tagging --bucket "$bucket" --key "$key" --version-id "$id"
  tags=$READ
  if [ "$lock" = 1 ]; then
    xml_reading "$ENDPOINT" "$ROOT" "$path?retention&$version" xml \
      get-object-retention --bucket "$bucket" --key "$key" --version-id "$id"
    retention=$READ
    xml_reading "$ENDPOINT" "$ROOT" "$path?legal-hold&$version" xml \
      get-object-legal-hold --bucket "$bucket" --key "$key" --version-id "$id"
    hold=$READ
  fi
  case $etag in
    *-*)
      parts='{}'
      for n in 1 2 3; do
        head_into "$ENDPOINT" "$ROOT" "$bucket" "$key" --part-number "$n" --version-id "$id" "${ssec[@]}"
        part=$READ
        parts=$(jq -c --arg n "$n" --argjson part "$part" \
          '.[$n] = ($part | if has("error") then . else {len: .ContentLength, count: .PartsCount} end)' <<<"$parts")
      done ;;
  esac
  printf '%s\n' "$x" "$head" "$data" "$tags" "$retention" "$hold" "$parts" | jq -cs --argjson lock "$lock" '
    . as [$x, $head, $body, $tags, $retention, $hold, $parts]
    | {key: "\($x.Key) @ \($x.VersionId)", value: ({latest: ($x.IsLatest == "true"), marker: false,
        listed: ($x | {ETag, Size: (.Size | if . == null then . else tonumber end), LastModified, StorageClass}),
        head: $head, body: $body, tags: $tags}
      + (if $lock == 1 then {retention: $retention, legal_hold: $hold} else {} end)
      + (if $parts == null then {} else {parts: $parts} end))}'
  discard "$work"
}

# all_versions <bucket> <file>: every entry of the paged version listing into the file, one a line; prints the error that
# ended the listing, if any
all_versions() {
  local bucket=$1 file=$2 key_marker= id_marker= query options page error truncated i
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
    page=$(read_xml "$ENDPOINT" "$ROOT" "$query" 'xml | (.EncodingType == "url") as $encoded | (.IsTruncated | flag) as $more
        | {entries: ([(.Version | list[] | version_entry(false; $encoded)),
             (.DeleteMarker | list[] | version_entry(true; $encoded))]),
           truncated: $more, key: (if $more then .NextKeyMarker | required | decoded($encoded) else "" end),
           id: (.NextVersionIdMarker // "")}' list-object-versions --bucket "$bucket" "${options[@]}")
    error=$(error_of "$page")
    [ "$error" = ok ] || { printf '%s\n' "$page"; return 0; }
    jq -c '.entries[]' <<<"$page" >>"$file"
    truncated=$(jq -r .truncated <<<"$page")
    [ "$truncated" = true ] || return 0
    key_marker=$(jq -r .key <<<"$page")
    id_marker=$(jq -r .id <<<"$page")
  done
  echo '{"error":"the version listing does not end"}'
}

# the settings of a bucket: name, query, operation, filter
settings_reads() {
  cat <<'READS'
versioning versioning get-bucket-versioning xml
lifecycle lifecycle get-bucket-lifecycle-configuration xml | with_header($headers; "x-amz-transition-default-minimum-object-size"; "TransitionDefaultMinimumObjectSize")
policy policy get-bucket-policy fromjson
encryption encryption get-bucket-encryption xml
tagging tagging get-bucket-tagging xml
object_lock object-lock get-object-lock-configuration xml
cors cors get-bucket-cors xml | if type == "object" and has("CORSRule") then {CORSRules: (.CORSRule | list)} else . end
location location get-bucket-location xml
notification notification get-bucket-notification-configuration xml
replication replication get-bucket-replication xml
READS
}

settings() {
  local bucket=$1 name query operation filter reads said=() READ SCRATCH SCRATCH_OF=
  XML_HEADERS=()
  reads=$(settings_reads)
  while read -r name query operation filter; do
    xml_reading "$ENDPOINT" "$ROOT" "/$bucket?$query" "$filter" "$operation" --bucket "$bucket" </dev/null
    said+=("$name" "$READ")
  done <<<"$reads"
  discard "$SCRATCH"
  jq -cn 'reduce range(0; $ARGS.positional | length; 2) as $i ({};
    .[$ARGS.positional[$i]] = ($ARGS.positional[$i + 1] | fromjson))' --args "${said[@]}"
}

# wait_all <pid>...: fails when one of them failed
wait_all() {
  local pid failed=0
  for pid; do wait "$pid" || failed=1; done
  return $failed
}

# gathered <directory> <how many> <file> [find arguments...]: the answers of jobs, one file each, as one object; a file
# that cannot be read, or fewer answers than jobs, is a failure and not a smaller object
gathered() {
  local directory=$1 expected=$2 file=$3
  shift 3
  find "$directory" -type f "$@" -exec cat {} + >"$file"
  jq -cs --argjson expected "$expected" \
    'if length == $expected then from_entries else error("\($expected) answers due, \(length) there") end' "$file"
}

# bucket_view <bucket> <work directory>: settings, versions and listings of one bucket
bucket_view() {
  local bucket=$1 work=$2 error lock=0 x n=0 pids=() listed delimited
  [ "$bucket" != lock ] || lock=1
  mkdir -p "$work/versions"
  settings "$bucket" >"$work/settings"
  error=$(all_versions "$bucket" "$work/listed")
  while IFS= read -r x; do
    n=$((n + 1))
    one_version "$bucket" "$x" "$lock" >"$work/versions/$n" </dev/null &
    pids+=($!)
    if [ ${#pids[@]} -ge "$OBSERVE_JOBS" ]; then wait_all "${pids[@]}"; pids=(); fi
  done <"$work/listed"
  wait_all "${pids[@]}"
  XML_HEADERS=()
  listed=$(read_xml "$ENDPOINT" "$ROOT" "/$bucket?list-type=2&encoding-type=url" \
    'xml | (.EncodingType == "url") as $encoded | [.Contents | list[] | .Key | required | decoded($encoded)]' \
    list-objects-v2 --bucket "$bucket" --no-paginate)
  delimited=$(read_xml "$ENDPOINT" "$ROOT" "/$bucket?delimiter=%2F&encoding-type=url" \
    'xml | (.EncodingType == "url") as $encoded | {keys: [.Contents | list[] | .Key | required | decoded($encoded)],
       prefixes: [.CommonPrefixes | list[] | .Prefix | required | decoded($encoded)]}' \
    list-objects --bucket "$bucket" --delimiter / --no-paginate)
  gathered "$work/versions" "$n" "$work/all" >"$work/entries"
  jq -cn --slurpfile settings "$work/settings" --slurpfile versions "$work/entries" --argjson error "${error:-null}" \
    --argjson listed "$listed" --argjson delimited "$delimited" \
    '{settings: $settings[0], versions: $versions[0], list: $listed, list_delimited: $delimited}
     + (if $error == null then {} else {list_error: $error} end)'
}

# one_bucket <bucket> <work directory> <file>: {"key": bucket, value}
one_bucket() {
  bucket_view "$1" "$2" >"$3.view"
  jq -c --arg key "$1" '{$key, value: .}' "$3.view" >"$3"
}

# s3_view <work directory>: {"buckets": .., "uploads": ..}
s3_view() {
  local work=$1 top names bucket n=0 m=0 open= name sse options headers parts listed buckets uploads pids=()
  mkdir -p "$work/buckets" "$work/uploads"
  XML_HEADERS=()
  top=$(read_xml "$ENDPOINT" "$ROOT" / \
    'xml | [(.Buckets | section | .Bucket) | list[] | .Name | required] | sort' list-buckets)
  names=$(jq -r 'if type == "array" then .[] else error("the buckets cannot be listed: \(tojson)") end' <<<"$top")
  if [ -n "$names" ]; then
    while IFS= read -r bucket; do
      n=$((n + 1))
      one_bucket "$bucket" "$work/b$n" "$work/buckets/$n" </dev/null &
      pids+=($!)
      if [ ${#pids[@]} -ge "$OBSERVE_GROUPS" ]; then wait_all "${pids[@]}"; pids=(); fi
    done <<<"$names"
  fi
  wait_all "${pids[@]}"
  [ ! -f "$CTX/open" ] || open=$(sort -u "$CTX/open")
  if [ -n "$open" ]; then
    while IFS= read -r name; do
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
        'xml | [.Part | list[] | {key: (.PartNumber | required), value: [(.ETag | required), (.Size | required | tonumber)]}]
           | from_entries' \
        list-parts --bucket "$U_BUCKET" --key "$U_KEY" --upload-id "$U_ID" "${options[@]}" --no-paginate </dev/null)
      XML_HEADERS=()
      listed=$(read_xml "$ENDPOINT" "$ROOT" "/$U_BUCKET?uploads&prefix=$(url_value "$U_KEY")" \
        "xml | [.Upload | list[] | (.UploadId | required) == $(jq -cn --arg id "$U_ID" '$id')] | sort" \
        list-multipart-uploads --bucket "$U_BUCKET" --prefix "$U_KEY" --no-paginate </dev/null)
      jq -cn --arg key "$name" --argjson parts "$parts" --argjson listed "$listed" '{$key, value: {$parts, $listed}}' \
        >"$work/uploads/$name"
      m=$((m + 1))
    done <<<"$open"
  fi
  buckets=$(gathered "$work/buckets" "$n" "$work/all-buckets" ! -name '*.view')
  uploads=$(gathered "$work/uploads" "$m" "$work/all-uploads")
  printf '%s\n' "$buckets" "$uploads" | jq -cs '{buckets: .[0], uploads: .[1]}'
}

# status_of <answer>: the HTTP status of a read
status_of() { jq -r 'if has("error") then (.error | split("/") | last | tonumber? // .) else 200 end' <<<"$1"; }

# one_identity <label> <credentials> <work directory> <file>: {"key": label, value}
one_identity() {
  local label=$1 cred=$2 work=$3 names get put get_cfg answer written said key id
  XML_HEADERS=()
  names=$(read_xml "$ENDPOINT" "$cred" / \
    'xml | [(.Buckets | section | .Bucket) | list[] | .Name | required] | sort' list-buckets)
  names=$(jq -c 'if type == "object" then .error else . end' <<<"$names")
  get=$(read_back get-object "$ENDPOINT" "$cred" plain meta "$work/get")
  put=$(api "$ENDPOINT" "$cred" s3api put-object --bucket cfg --key "probe/$label" --body "$(literal x)")
  get_cfg=$(read_back get-object "$ENDPOINT" "$cred" cfg private "$work/get_cfg")
  said=$(error_of "$put")
  if [ "$said" = ok ]; then # leave no trace in the compared data
    answer=$(must "$ENDPOINT" "$ROOT" s3api list-object-versions --bucket cfg --prefix "probe/$label")
    written=$(jq -r '(.Versions // []) + (.DeleteMarkers // []) | .[]
      | if (.Key | type) == "string" and (.VersionId | type) == "string" then "\(.Key)\t\(.VersionId)"
        else error("an entry without a key or a version") end' <<<"$answer")
    if [ -n "$written" ]; then
      while IFS=$'\t' read -r key id; do
        must "$ENDPOINT" "$ROOT" s3api delete-object --bucket cfg --key "$key" --version-id "$id" >/dev/null
      done <<<"$written"
    fi
  fi
  get=$(error_of "$get")
  get_cfg=$(error_of "$get_cfg")
  jq -cn --arg key "$label" --argjson list_buckets "$names" --arg get "$get" --arg put "$said" --arg get_cfg "$get_cfg" \
    '{$key, value: {$list_buckets, $get, $put, $get_cfg}}' >"$4"
}

# credentials_view <work directory>: what every identity created during the run may do: behaviour, not admin answers
credentials_view() {
  local work=$1 label cred n=0 answer status identities out path pids=()
  mkdir -p "$work/identities"
  [ -f "$CTX/creds" ] || : >"$CTX/creds"
  identities=$(awk -F'\t' '{ last[$1] = $0 } END { for (label in last) print last[label] }' "$CTX/creds" | sort)
  if [ -n "$identities" ]; then
    while IFS=$'\t' read -r label cred; do
      n=$((n + 1))
      mkdir -p "$work/i$n"
      one_identity "$label" "$cred" "$work/i$n" "$work/identities/$n" </dev/null &
      pids+=($!)
      if [ ${#pids[@]} -ge "$OBSERVE_GROUPS" ]; then wait_all "${pids[@]}"; pids=(); fi
    done <<<"$identities"
  fi
  wait_all "${pids[@]}"
  out=$(gathered "$work/identities" "$n" "$work/all-identities")
  XML_HEADERS=()
  for path in /cfg/public/hello /cfg/private; do
    answer=$(read_back get-object "$ENDPOINT" anonymous cfg "${path#/cfg/}" "$work/probe")
    status=$(status_of "$answer")
    out=$(jq -c --arg key "anonymous $path" --argjson status "$status" '.[$key] = $status' <<<"$out")
  done
  printf '%s\n' "$out"
}

# observe <file> <with the admin view: 0|1>
observe() {
  local file=$1 work identities since
  work=$(mktemp -d)
  since=${EPOCHREALTIME/./}
  identities=$(credentials_view "$work")
  took "${TURN:-} look: identities" "$since"
  since=${EPOCHREALTIME/./}
  s3_view "$work" >"$work/s3"
  took "${TURN:-} look: buckets and uploads" "$since"
  since=${EPOCHREALTIME/./}
  if [ "$2" = 1 ]; then admin_dump >"$work/admin"; else echo '{}' >"$work/admin"; fi
  took "${TURN:-} look: admin" "$since"
  jq -S -n --argjson identities "$identities" --slurpfile s3 "$work/s3" --slurpfile admin "$work/admin" \
    '{$identities} + $s3[0] + {admin: $admin[0]}' >"$file"
  find "$work" -type f -delete
  find "$work" -depth -type d -empty -delete
}
