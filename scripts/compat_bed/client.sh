# The client of the compatibility bed. Sourced, not run.
#
# Every S3 operation goes through the AWS CLI of the official image. Only the repeated read-back comparisons go through
# curl with request signing: objects (head_object, get-object) and the XML answers about them and their buckets
# (read_xml). The first call of each kind, and of each error answer, takes both: for an object both have to answer the
# same, for an XML answer both have to take or refuse it alike. Each call is one line of $CALLS: transport, kind, "ok" or
# the error. coverage_of_calls prints the counts and fails for a kind the CLI never made.
#
# Credentials are "access:secret[:session token]"; "anonymous" signs nothing.

BED_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
XML_HEADERS=()
# what the CLI answered, by "kind|outcome", and the headers of the customer keys, as far as this shell knows them
declare -A CLI_SAW=() SSEC_OF=()

# the options of a call whose value selects another variant of the request
VARIANT_VALUES=" --server-side-encryption --sse-customer-algorithm --checksum-algorithm --checksum-mode --storage-class \
--metadata-directive --object-lock-mode --object-lock-legal-hold-status --copy-source-sse-customer-algorithm "

# kind_into <service> <operation> [arguments...]: sets KIND: the operation and the names of its options, without bucket
# and key, in order; no process, a read asks for it every time
kind_into() {
  local LC_ALL=C service=$1 operation=$2 names=() name i
  shift 2
  [ "$service" = s3api ] || operation="$service:$operation"
  while [ $# -gt 0 ]; do
    name=$1
    shift
    case $name in
      --bucket | --key) ;;
      --*)
        case $name:${1:-} in
          --range:bytes=-*) name=range=suffix ;;
          *) case $VARIANT_VALUES in *" $name "*) name="${name#--}=${1:-}" ;; *) name=${name#--} ;; esac ;;
        esac
        for ((i = ${#names[@]}; i > 0; i--)); do
          [[ ${names[i - 1]} > $name ]] || break
          names[i]=${names[i - 1]}
        done
        names[i]=$name ;;
      *) continue ;;
    esac
    case ${1:---} in --*) ;; *) shift ;; esac
  done
  KIND=$operation
  [ ${#names[@]} = 0 ] || KIND+=" ${names[*]}"
}

# kind_of <service> <operation> [arguments...]: the same, printed
kind_of() {
  local KIND
  kind_into "$@"
  printf '%s\n' "$KIND"
}
  local service=$1 operation=$2 names=() name
  shift 2
  [ "$service" = s3api ] || operation="$service:$operation"
  while [ $# -gt 0 ]; do
    name=$1
    shift
    case $name in
      --bucket | --key) ;;
      --*)
        case $name:${1:-} in
          --range:bytes=-*) names+=(range=suffix) ;;
          *) case $VARIANT_VALUES in *" $name "*) names+=("${name#--}=${1:-}") ;; *) names+=("${name#--}") ;; esac ;;
        esac ;;
      *) continue ;;
    esac
    case ${1:---} in --*) ;; *) shift ;; esac
  done
  [ ${#names[@]} = 0 ] || operation="$operation $(printf '%s\n' "${names[@]}" | sort | tr '\n' ' ')"
  printf '%s\n' "${operation% }"

# signed_into <credentials>: sets SIGNED; how a request is signed is a variant of its kind too
signed_into() {
  case $1 in anonymous) SIGNED=' anonymous' ;; *:*:*) SIGNED=' session-token' ;; *) SIGNED= ;; esac
}

# signed_as <credentials>: the same, printed
signed_as() {
  local SIGNED
  signed_into "$1"
  [ -z "$SIGNED" ] || printf '%s\n' "$SIGNED"
}
  case $1 in anonymous) echo ' anonymous' ;; *:*:*) echo ' session-token' ;; esac

count() { printf '%s\t%s\t%s\n' "$1" "$2" "$3" >>"$CALLS"; }

# discard <work directory>: a directory of temporary files of this client
discard() { rm -f "$1"/* && rmdir "$1"; }

# scratch: sets SCRATCH, the directory where the reads of this shell keep their temporary files: made once and used again,
# one for each process, so that jobs side by side never share it
scratch() {
  if [ "${SCRATCH_OF:-}" != "$BASHPID" ]; then
    SCRATCH=$(mktemp -d)
    SCRATCH_OF=$BASHPID
  fi
}

# cli <endpoint> <credentials> <aws arguments...>: one JSON object, the answer or {"error": "<code>/<status>"}
cli() {
  local endpoint=$1 credentials=$2 ak sk token sign=() work code=0 name status said
  shift 2
  if [ "$credentials" = anonymous ]; then sign=(--no-sign-request); else IFS=: read -r ak sk token <<<"$credentials"; fi
  work=$(mktemp -d)
  # one attempt, and checksums only where the caller asks: the CLI would otherwise add one to every upload, which is
  # another request and another stored object than the bed means to make
  LC_ALL=C.UTF-8 AWS_DEFAULT_REGION=us-east-1 AWS_MAX_ATTEMPTS=1 AWS_EC2_METADATA_DISABLED=true \
  AWS_REQUEST_CHECKSUM_CALCULATION=when_required AWS_RESPONSE_CHECKSUM_VALIDATION=when_required \
  AWS_ACCESS_KEY_ID=${ak:-} AWS_SECRET_ACCESS_KEY=${sk:-} AWS_SESSION_TOKEN=${token:-} \
    aws --endpoint-url "$endpoint" --no-verify-ssl --no-cli-pager --output json --debug --cli-connect-timeout 5 \
    --cli-read-timeout 120 "${sign[@]}" "$@" </dev/null >"$work/out" 2>"$work/err" || code=$?
  if [ "$code" = 0 ]; then
    if [ -s "$work/out" ]; then
      jq -cS -s 'if length == 1 and (.[0] | type) == "object" then .[0] else error("not one object") end' \
        "$work/out" 2>/dev/null || { echo "client: the answer of aws $* is not one JSON object" >&2; code=2; }
    else
      echo '{}'
    fi
    discard "$work"
    return "$code"
  fi
  name=$(sed -n 's/^.*An error occurred (\([^)]*\)) when calling the [A-Za-z0-9]* operation.*$/\1/p' "$work/err" | tail -n 1)
  # the request line of the HTTP library ends with the status and the length; a path holds no raw quote or space
  status=$(sed -n 's/^.*"[A-Z]* [^ "]* HTTP\/1\.[01]" \([0-9][0-9][0-9]\) [^ ]*$/\1/p' "$work/err" | tail -n 1)
  said=$(sed -n 's/^aws: \[ERROR\]: //p' "$work/err" | tail -n 1)
  discard "$work"
  if [ -n "$name" ]; then
    [ -n "$status" ] || { echo "client: a refusal ($name) without an HTTP status: aws $*" >&2; return 2; }
    jq -cn --arg error "$name/$status" '{$error}'
  else
    [ -n "$said" ] || { echo "client: aws ended with $code and said nothing: $*" >&2; return 2; }
    jq -cn --arg error "transport: ${said:0:160}" '{$error}'
  fi
}

# error_of <answer>: "ok", or the error it holds; no answer at all is neither
error_of() {
  jq -rs 'if length != 1 then error("not an answer")
    else .[0] | if type == "object" and has("error") then .error else "ok" end end' <<<"$1"
}

# required <jq filter> <answer>: the text the filter names; an answer without it ends the bed
required() {
  local said
  said=$(jq -r "$1 | strings" <<<"$2")
  [ -n "$said" ] || { echo "client: an answer without $1: ${2:0:300}" >&2; return 1; }
  printf '%s\n' "$said"
}

# digest [file]: the SHA-256 of the file, or of the input; one that cannot be taken is a failure and not an empty text
digest() {
  local said
  said=$(sha256sum "$@")
  said=${said%% *}
  [ ${#said} = 64 ] || { echo "client: no digest of ${1:-the input}" >&2; return 1; }
  printf '%s\n' "$said"
}

# outcome <answer jq wrote>: sets OUTCOME to what error_of says of it, without a process where no error can be in it
outcome() {
  case $1 in
    '' | *$'\n'* | *'"error"'*) OUTCOME=$(error_of "$1") ;;
    *) OUTCOME=ok ;;
  esac
}
  local said
  said=$(cat "$@" | sha256sum)
  said=${said%% *}
  [ ${#said} = 64 ] || { echo "client: no digest of ${1:-the input}" >&2; return 1; }
  printf '%s\n' "$said"

# api <endpoint> <credentials> <service> <operation> [arguments...]: a call through the CLI, counted
api() {
  local answer kind signed error
  answer=$(cli "$@")
  kind=$(kind_of "${@:3}")
  signed=$(signed_as "$2")
  error=$(error_of "$answer")
  count cli "$kind$signed" "$error"
  printf '%s\n' "$answer"
}

# must <endpoint> <credentials> <service> <operation> [arguments...]: a call of the bed's own set-up or clean-up, where
# any error answer ends the bed; prints the answer
must() {
  local answer said
  answer=$(api "$@")
  said=$(error_of "$answer")
  [ "$said" = ok ] || { echo "client: ${*:3} failed: $said" >&2; return 1; }
  printf '%s\n' "$answer"
}

# encoded <text> <1: "/" stays as it is>: sets ENCODED to the text percent-encoded, byte by byte, as jq's @uri does
encoded() {
  local LC_ALL=C text=$1 slash=$2 i byte code
  ENCODED=
  for ((i = 0; i < ${#text}; i++)); do
    byte=${text:i:1}
    case $byte in
      [a-zA-Z0-9.~_-]) ;;
      /) [ "$slash" = 1 ] || byte=%2F ;;
      *) printf -v code '%d' "'$byte"
        printf -v byte '%%%02X' $((code & 255)) ;;
    esac
    ENCODED+=$byte
  done
}

# url_path <key>: each name of the path percent-encoded
url_path() {
  local ENCODED
  encoded "$1" 1
  printf '%s\n' "$ENCODED"
}

# url_value <text>: percent-encoded as a value of a query
url_value() {
  local ENCODED
  encoded "$1" 0
  printf '%s\n' "$ENCODED"
}

# fetch <endpoint> <credentials> <method> <path and query> <headers file> <body file> [curl arguments...]: prints the status
fetch() {
  local endpoint=$1 credentials=$2 method=$3 path=$4 headers=$5 body=$6 ak sk token sign=()
  shift 6
  if [ "$credentials" != anonymous ]; then
    IFS=: read -r ak sk token <<<"$credentials"
    sign=(--aws-sigv4 aws:amz:us-east-1:s3 --user "$ak:$sk" -H "x-amz-content-sha256: UNSIGNED-PAYLOAD")
    [ -z "$token" ] || sign+=(-H "x-amz-security-token: $token")
  fi
  # curl leaves a file alone when it has nothing to write, and the files are used again
  : >"$headers"
  : >"$body"
  if [ "$method" = HEAD ]; then set -- -I "$@"; else set -- -X "$method" "$@"; fi
  curl -sk --max-time 120 -D "$headers" -o "$body" -w '%{http_code}' "${sign[@]}" "$@" "$endpoint$path"
}

# the headers of a response as head-object of the CLI shows them; names the CLI does not know are left out, and the names
# of user metadata keep the case the server sent them in
HEAD_JQ='
  def time: sub("\r$"; "") | strptime("%a, %d %b %Y %H:%M:%S GMT") | strftime("%Y-%m-%dT%H:%M:%S+00:00");
  # a time of a header as the CLI shows it: six digits of a fraction, none when it is zero
  def as_cli: sub("Z$"; "") | if test("\\.0+$") then sub("\\.0+$"; "")
    elif test("\\.[0-9]+$") then capture("^(?<whole>.*)\\.(?<part>[0-9]+)$") | "\(.whole).\((.part + "00000")[0:6])"
    else . end | . + "+00:00";
  [split("\n")[] | sub("\r$"; "") | select(test("^[^ :]+:")) | capture("^(?<given>[^:]+): ?(?<value>.*)$")
    | . + {name: (.given | ascii_downcase)}] as $h
  | {"content-length": "ContentLength", "etag": "ETag", "content-type": "ContentType", "content-encoding": "ContentEncoding",
     "content-disposition": "ContentDisposition", "content-language": "ContentLanguage", "cache-control": "CacheControl",
     "expires": "ExpiresString", "x-amz-version-id": "VersionId", "last-modified": "LastModified",
     "x-amz-storage-class": "StorageClass", "x-amz-server-side-encryption": "ServerSideEncryption",
     "x-amz-server-side-encryption-aws-kms-key-id": "SSEKMSKeyId",
     "x-amz-server-side-encryption-customer-algorithm": "SSECustomerAlgorithm",
     "x-amz-server-side-encryption-customer-key-md5": "SSECustomerKeyMD5", "x-amz-mp-parts-count": "PartsCount",
     "x-amz-object-lock-mode": "ObjectLockMode", "x-amz-object-lock-retain-until-date": "ObjectLockRetainUntilDate",
     "x-amz-object-lock-legal-hold": "ObjectLockLegalHoldStatus", "x-amz-checksum-crc32": "ChecksumCRC32",
     "x-amz-checksum-crc32c": "ChecksumCRC32C", "x-amz-checksum-sha1": "ChecksumSHA1",
     "x-amz-checksum-sha256": "ChecksumSHA256", "x-amz-checksum-crc64nvme": "ChecksumCRC64NVME",
     "x-amz-checksum-type": "ChecksumType", "x-amz-expiration": "Expiration",
     "x-amz-replication-status": "ReplicationStatus", "x-amz-delete-marker": "DeleteMarker", "x-amz-restore": "Restore"
    } as $names
  | reduce $h[] as $line ({Metadata: {}};
      if ($line.name | startswith("x-amz-meta-")) then .Metadata[$line.given[11:]] = $line.value
      elif $names[$line.name] then
        $names[$line.name] as $k
        | .[$k] = (if $k == "ContentLength" or $k == "PartsCount" then ($line.value | tonumber)
                   elif $k == "DeleteMarker" then $line.value == "true"
                   elif $k == "LastModified" then ($line.value | time)
                   elif $k == "ObjectLockRetainUntilDate" then ($line.value | as_cli)
                   else $line.value end)
      else . end)'

# only the fields the bed compares, so that both transports say the same
HEAD_FIELDS='with_entries(select(.key | IN("ContentLength", "ETag", "ContentType", "ContentEncoding", "ContentDisposition",
  "ContentLanguage", "CacheControl", "ExpiresString", "Metadata", "VersionId", "LastModified", "StorageClass",
  "ServerSideEncryption", "SSEKMSKeyId", "SSECustomerAlgorithm", "SSECustomerKeyMD5", "PartsCount", "ObjectLockMode",
  "ObjectLockRetainUntilDate", "ObjectLockLegalHoldStatus", "ChecksumCRC32", "ChecksumCRC32C", "ChecksumSHA1",
  "ChecksumSHA256", "ChecksumCRC64NVME", "ChecksumType", "Expiration", "ReplicationStatus", "DeleteMarker", "Restore",
  "error")))'

# ssec_headers <customer key>: sets HEADERS of the curl request that carries it; the digests of a key are taken once
ssec_headers() {
  local key md5
  if [ -z "${SSEC_OF[$1]:-}" ]; then
    key=$(printf '%s' "$1" | base64 | tr -d '\n')
    md5=$(printf '%s' "$1" | md5sum | cut -c1-32)
    md5=$(printf '%b' "$(sed 's/../\\x&/g' <<<"$md5")" | base64)
    SSEC_OF[$1]="$key $md5"
  fi
  read -r key md5 <<<"${SSEC_OF[$1]}"
  HEADERS=(-H "x-amz-server-side-encryption-customer-algorithm: AES256"
    -H "x-amz-server-side-encryption-customer-key: $key" -H "x-amz-server-side-encryption-customer-key-md5: $md5")
}
  local key md5
  key=$(printf '%s' "$1" | base64 | tr -d '\n')
  md5=$(printf '%s' "$1" | md5sum | cut -c1-32)
  md5=$(printf '%b' "$(sed 's/../\\x&/g' <<<"$md5")" | base64)
  HEADERS=(-H "x-amz-server-side-encryption-customer-algorithm: AES256"
    -H "x-amz-server-side-encryption-customer-key: $key" -H "x-amz-server-side-encryption-customer-key-md5: $md5")

# read_options <aws options...>: sets QUERY and HEADERS of the curl request that asks the same
read_options() {
  QUERY= HEADERS=()
  local extra=()
  while [ $# -gt 0 ]; do
    case $1 in
      --version-id) QUERY+="&versionId=$(url_value "$2")" ;;
      --part-number) QUERY+="&partNumber=$2" ;;
      --range) extra+=(-H "range: $2") ;;
      --checksum-mode) extra+=(-H "x-amz-checksum-mode: $2") ;;
      --sse-customer-algorithm) [ "$2" = AES256 ] || { echo "client: no curl form of the algorithm $2" >&2; return 2; } ;;
      --sse-customer-key) ssec_headers "$2" ;;
      *) echo "client: a read has no curl form of $1" >&2; return 2 ;;
    esac
    shift 2
  done
  HEADERS+=("${extra[@]}")
  QUERY=${QUERY:+?${QUERY#&}}
}

# curl_read <head-object|get-object> <endpoint> <credentials> <bucket> <key> <body file> [options...]: sets READ
curl_read() {
  local operation=$1 endpoint=$2 credentials=$3 bucket=$4 key=$5 out=$6 method=GET code status ENCODED
  shift 6
  [ "$operation" = head-object ] && method=HEAD
  read_options "$@"
  scratch
  encoded "$key" 1
  status=$(fetch "$endpoint" "$credentials" "$method" "/$bucket/$ENCODED$QUERY" "$SCRATCH/headers" "$out" "${HEADERS[@]}") ||
    { READ='{"error":"transport: curl"}'; return 0; }
  case $status in
    2??) READ=$(jq -cSR -s "$HEAD_JQ | $HEAD_FIELDS" "$SCRATCH/headers") ;;
    *)
      # a head has no body: the CLI names the error by the status
      code=$status
      [ "$operation" = head-object ] || code=$(sed -n 's/.*<Code>\([A-Za-z0-9.]*\)<\/Code>.*/\1/p' "$out" | head -n 1)
      READ=$(jq -cn --arg error "${code:-$status}/$status" '{$error}') ;;
  esac
}

# read_curl <the same>: the answer, printed
read_curl() {
  local READ
  curl_read "$@"
  printf '%s\n' "$READ"
}
  local operation=$1 endpoint=$2 credentials=$3 bucket=$4 key=$5 out=$6 method=GET code status work
  shift 6
  [ "$operation" = head-object ] && method=HEAD
  read_options "$@"
  work=$(mktemp -d)
  status=$(fetch "$endpoint" "$credentials" "$method" "/$bucket/$(url_path "$key")$QUERY" "$work/headers" "$out" "${HEADERS[@]}") ||
    { discard "$work"; jq -cn '{error: "transport: curl"}'; return 0; }
  case $status in
    2??) jq -cSR -s "$HEAD_JQ | $HEAD_FIELDS" "$work/headers" ;;
    *)
      # a head has no body: the CLI names the error by the status
      code=$status
      [ "$operation" = head-object ] || code=$(sed -n 's/.*<Code>\([A-Za-z0-9.]*\)<\/Code>.*/\1/p' "$out" | head -n 1)
      jq -cn --arg error "${code:-$status}/$status" '{$error}' ;;
  esac
  discard "$work"

# cli_saw <kind> <ok or error>: whether the CLI answered so already, in this shell or in another
cli_saw() {
  local at="$1|$2"
  [ -z "${CLI_SAW[$at]:-}" ] || return 0
  [ -f "$CALLS" ] && awk -v want="cli	$1	$2" '$0 == want { found = 1; exit } END { exit !found }' "$CALLS" || return 1
  CLI_SAW[$at]=1
}
  [ -f "$CALLS" ] && awk -v want="cli	$1	$2" '$0 == want { found = 1; exit } END { exit !found }' "$CALLS"

# reading <head-object|get-object> <endpoint> <credentials> <bucket> <key> <body file> [options...]: curl, and on the
# first call of its kind (or of its error answer) the CLI as well, which has to say the same; sets READ
reading() {
  local operation=$1 endpoint=$2 credentials=$3 bucket=$4 key=$5 out=$6 answer seen kind error ours theirs file=()
  local KIND SIGNED OUTCOME
  shift 6
  curl_read "$operation" "$endpoint" "$credentials" "$bucket" "$key" "$out" "$@"
  answer=$READ
  kind_into s3api "$operation" "$@"
  signed_into "$credentials"
  kind=$KIND$SIGNED
  outcome "$answer"
  error=$OUTCOME
  count curl "$kind" "$error"
  if ! cli_saw "$kind" "$error"; then
    [ "$operation" = get-object ] && file=("$out.cli")
    seen=$(api "$endpoint" "$credentials" s3api "$operation" --bucket "$bucket" --key "$key" "$@" "${file[@]}")
    seen=$(jq -cS "$HEAD_FIELDS" <<<"$seen")
    if [ "$seen" != "$answer" ]; then
      echo "client: curl and the AWS CLI differ for $operation $bucket/$key $*: curl $answer, cli $seen" >&2
      return 3
    fi
    if [ "$operation" = get-object ] && [ "$error" = ok ]; then
      ours=$(digest "$out")
      theirs=$(digest "$out.cli")
      if [ "$ours" != "$theirs" ]; then
        echo "client: curl and the AWS CLI differ in the bytes of $bucket/$key $*" >&2
        return 3
      fi
    fi
    rm -f "$out.cli"
    CLI_SAW["$kind|$error"]=1
  fi
  READ=$answer
}

# read_back <the same>: the answer, printed
read_back() {
  local READ
  reading "$@"
  printf '%s\n' "$READ"
}
  local operation=$1 endpoint=$2 credentials=$3 bucket=$4 key=$5 out=$6 answer seen kind signed error ours theirs file=()
  shift 6
  answer=$(read_curl "$operation" "$endpoint" "$credentials" "$bucket" "$key" "$out" "$@")
  kind=$(kind_of s3api "$operation" "$@")
  signed=$(signed_as "$credentials")
  kind+=$signed
  error=$(error_of "$answer")
  count curl "$kind" "$error"
  if ! cli_saw "$kind" "$error"; then
    [ "$operation" = get-object ] && file=("$out.cli")
    seen=$(api "$endpoint" "$credentials" s3api "$operation" --bucket "$bucket" --key "$key" "$@" "${file[@]}")
    seen=$(jq -cS "$HEAD_FIELDS" <<<"$seen")
    if [ "$seen" != "$answer" ]; then
      echo "client: curl and the AWS CLI differ for $operation $bucket/$key $*: curl $answer, cli $seen" >&2
      return 3
    fi
    if [ "$operation" = get-object ] && [ "$error" = ok ]; then
      ours=$(digest "$out")
      theirs=$(digest "$out.cli")
      if [ "$ours" != "$theirs" ]; then
        echo "client: curl and the AWS CLI differ in the bytes of $bucket/$key $*" >&2
        return 3
      fi
    fi
    rm -f "$out.cli"
  fi
  printf '%s\n' "$answer"

# head_into <endpoint> <credentials> <bucket> <key> [options...]: sets READ
head_into() { reading head-object "$1" "$2" "$3" "$4" /dev/null "${@:5}"; }

# head_object <the same>: the answer, printed
head_object() { read_back head-object "$1" "$2" "$3" "$4" /dev/null "${@:5}"; }

# xml_reading <endpoint> <credentials> <path and query> <jq filter of the answer> <aws arguments of s3api...>: a repeated
# read of an XML answer (settings, tags, listings) with curl and the headers of XML_HEADERS; sets READ. The filter sees the
# response headers as $headers.
xml_reading() {
  local endpoint=$1 credentials=$2 path=$3 filter=$4 status answer= kind error code seen said KIND SIGNED OUTCOME
  shift 4
  scratch
  status=$(fetch "$endpoint" "$credentials" GET "$path" "$SCRATCH/headers" "$SCRATCH/answer" "${XML_HEADERS[@]}") || status=
  case $status in
    '') answer='{"error":"transport: curl"}' ;;
    # jq would take bytes that are not text and put other characters in their place
    2??) iconv -f utf-8 -t utf-8 "$SCRATCH/answer" >/dev/null 2>&1 &&
      answer=$(jq -cRs -L "$BED_DIR" --rawfile headers "$SCRATCH/headers" "include \"xml\"; $filter" "$SCRATCH/answer") ||
      answer= ;;
    *)
      code=$(sed -n 's/.*<Code>\([A-Za-z0-9.]*\)<\/Code>.*/\1/p' "$SCRATCH/answer" | head -n 1)
      answer=$(jq -cn --arg error "${code:-$status}/$status" '{$error}') ;;
  esac
  [ -n "$answer" ] || { echo "client: the answer of $path cannot be read" >&2; return 2; }
  kind_into s3api "$@"
  signed_into "$credentials"
  kind=$KIND$SIGNED
  outcome "$answer"
  error=$OUTCOME
  count curl "$kind" "$error"
  if ! cli_saw "$kind" "$error"; then
    seen=$(api "$endpoint" "$credentials" s3api "$@")
    said=$(error_of "$seen")
    if [ "$said" != "$error" ]; then
      echo "client: curl and the AWS CLI differ for $*: curl $answer, cli $seen" >&2
      return 3
    fi
    CLI_SAW["$kind|$error"]=1
  fi
  READ=$answer
}

# read_xml <the same>: the answer, printed
read_xml() {
  local READ
  xml_reading "$@"
  printf '%s\n' "$READ"
}
  local endpoint=$1 credentials=$2 path=$3 filter=$4 work status answer= kind signed error code seen said
  shift 4
  work=$(mktemp -d)
  status=$(fetch "$endpoint" "$credentials" GET "$path" "$work/headers" "$work/body" "${XML_HEADERS[@]}") || status=
  case $status in
    '') answer='{"error":"transport: curl"}' ;;
    # jq would take bytes that are not text and put other characters in their place
    2??) iconv -f utf-8 -t utf-8 "$work/body" >/dev/null 2>&1 &&
      answer=$(jq -cRs -L "$BED_DIR" --rawfile headers "$work/headers" "include \"xml\"; $filter" "$work/body") || answer= ;;
    *)
      code=$(sed -n 's/.*<Code>\([A-Za-z0-9.]*\)<\/Code>.*/\1/p' "$work/body" | head -n 1)
      answer=$(jq -cn --arg error "${code:-$status}/$status" '{$error}') ;;
  esac
  discard "$work"
  [ -n "$answer" ] || { echo "client: the answer of $path cannot be read" >&2; return 2; }
  kind=$(kind_of s3api "$@")
  signed=$(signed_as "$credentials")
  kind+=$signed
  error=$(error_of "$answer")
  count curl "$kind" "$error"
  if ! cli_saw "$kind" "$error"; then
    seen=$(api "$endpoint" "$credentials" s3api "$@")
    said=$(error_of "$seen")
    if [ "$said" != "$error" ]; then
      echo "client: curl and the AWS CLI differ for $*: curl $answer, cli $seen" >&2
      return 3
    fi
  fi
  printf '%s\n' "$answer"

# took <phase> <since>: a line of $PHASES with the seconds since then; <since> is ${EPOCHREALTIME/./}
took() {
  local tenths=$(((${EPOCHREALTIME/./} - $2) / 100000))
  printf '%s\t%d.%d\n' "$1" $((tenths / 10)) $((tenths % 10)) >>"${PHASES:-/dev/null}"
}

# phase_table <file of took lines>...: the seconds of each phase in each file, and their sum over the files; then the same
# summed over the phases that differ only in the turn, their first word
phase_table() {
  awk -F'\t' '
    FNR == 1 { files++ }
    { kind = $1; sub(/^[^ ]* /, "", kind)
      if (!($1 in seen)) { seen[$1] = 1; phase[++phases] = $1 }
      if (!(kind in of)) { of[kind] = 1; class[++classes] = kind }
      one[$1, files] += $2; sum[kind, files] += $2 }
    function row(name, values,   f, total, line) {
      line = ""
      for (f = 1; f <= files; f++) { line = line sprintf("%9.1f", values[name, f]); total += values[name, f] }
      printf "%s%10.1f  %s\n", line, total, name
    }
    END {
      for (i = 1; i <= phases; i++) row(phase[i], one)
      print "summed over the turns:"
      for (i = 1; i <= classes; i++) row(class[i], sum)
    }' "$@"
}

# the calls by kind, and whether the CLI made each kind and saw each error answer
coverage_of_calls() {
  [ -s "$CALLS" ] || { echo "no call was made"; return 1; }
  awk -F'\t' '
    { kinds[$2] = 1; n[$1, $2]++; answers[$2 "\t" $3] = 1; if ($1 == "cli") seen[$2 "\t" $3] = 1 }
    END {
      printf "%-90s%8s%8s\n", "kind of call", "cli", "curl"
      for (k in kinds) printf "%-90s%8d%8d\n", k, n["cli", k], n["curl", k] | "sort"
      close("sort")
      for (k in kinds) if (!n["cli", k]) { print "no AWS CLI call: " k; missing = 1 }
      for (a in answers) if (!(a in seen)) {
        split(a, part, "\t")
        if (n["cli", part[1]]) { print "no AWS CLI call saw the answer " part[2] " of " part[1]; missing = 1 }
      }
      exit missing
    }' "$CALLS"
}
