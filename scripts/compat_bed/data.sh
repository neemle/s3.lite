# The data set of the compatibility bed: what the first server writes (write_initial, admin_initial) and what a server
# writes on top of data it did not create (modify, admin_modify; turn "b" the second server, "a" the first one again).
# Sourced after client.sh, payload.sh and admin.sh. $ENDPOINT is the server, $OPS the outcome of each operation, $CTX what
# later turns continue from, $DRIVE_COUNT and $KMS the layout.

TURNS=(b a)
WEBHOOK_ARN=arn:minio:sqs::BED:webhook
HELPER_HOST=127.0.0.1:9100
TIER=BEDTIER
declare -A TIER_ACCOUNTS=([a]="BEDTIERKEYA001 bed-tier-secret-a-001" [b]="BEDTIERKEYB001 bed-tier-secret-b-001")

result() { printf '%s\t%s\n' "$1" "$2" >>"$OPS"; }

# op <label> <service> <operation> [arguments...]: a refusal is a finding and not a crash of the bed; sets ANSWER
op() {
  local label=$1 said
  shift
  ANSWER=$(api "$ENDPOINT" "$ROOT" "$@")
  said=$(error_of "$ANSWER")
  result "$label" "$said"
}

# field <jq filter>: of the last answer, empty when it has none
field() { jq -r "$1 // empty" <<<"$ANSWER"; }

mk() { op "bucket/$1" s3api create-bucket --bucket "$1" "${@:2}"; }
# put <bucket> <key> <file> [options...]
put() { op "put/$1/$2" s3api put-object --bucket "$1" --key "$2" --body "$3" "${@:4}"; }
versioned() { op "versioning/$1/${2:-Enabled}" s3api put-bucket-versioning --bucket "$1" --versioning-configuration "Status=${2:-Enabled}"; }
tag_set() { jq -cn --arg key "$1" --arg value "$2" '{TagSet: [{Key: $key, Value: $value}]}'; }
public_read() {
  jq -cn --arg resource "arn:aws:s3:::$1/$2*" '{Version: "2012-10-17",
    Statement: [{Effect: "Allow", Principal: {AWS: ["*"]}, Action: ["s3:GetObject"], Resource: [$resource]}]}'
}
ssec_options() { SSEC=(--sse-customer-algorithm AES256 --sse-customer-key "$1"); }

# --- multipart uploads: one directory per upload left open, which a later server continues ------------------------------

# start_upload <name> <label> <bucket> <key> <noise|text> <seed> <ssec key or -> <crc: 0|1> [options of the create...]
start_upload() {
  local dir="$CTX/pending/$1" label=$2 bucket=$3 key=$4 options=() said id=
  mkdir -p "$dir"
  [ "$7" = - ] || options=(--sse-customer-algorithm AES256 --sse-customer-key "$7")
  op "$label/create" s3api create-multipart-upload --bucket "$bucket" --key "$key" "${options[@]}" "${@:9}"
  said=$(error_of "$ANSWER")
  [ "$said" != ok ] || id=$(required .UploadId "$ANSWER")
  printf '%s\n' "$bucket" "$key" "$id" "$5" "$6" "$7" "$8" "$label" >"$dir/upload"
  : >"$dir/parts"
  [ "$said" = ok ] || mv "$dir/upload" "$dir/refused"
}

# upload_of <name>: sets U_BUCKET, U_KEY, U_ID, U_MAKE, U_SEED, U_SSEC, U_CRC and U_OPTIONS; false when there is none
upload_of() {
  local lines
  [ -f "$CTX/pending/$1/upload" ] || return 1
  mapfile -t lines <"$CTX/pending/$1/upload"
  U_BUCKET=${lines[0]} U_KEY=${lines[1]} U_ID=${lines[2]} U_MAKE=${lines[3]} U_SEED=${lines[4]} U_SSEC=${lines[5]}
  U_CRC=${lines[6]} U_OPTIONS=()
  [ "$U_SSEC" = - ] || U_OPTIONS=(--sse-customer-algorithm AES256 --sse-customer-key "$U_SSEC")
}

# add_part <name> <label> <size>
add_part() {
  local label=$2 n data sum=() crc= said etag
  upload_of "$1" || return 0
  n=$(wc -l <"$CTX/pending/$1/parts")
  n=$((n + 1))
  data=$("$U_MAKE" "$3" $((U_SEED + n)))
  if [ "$U_CRC" = 1 ]; then
    crc=$(crc32c_b64 "$data")
    sum=(--checksum-crc32-c "$crc")
  fi
  op "$label/part$n" s3api upload-part --bucket "$U_BUCKET" --key "$U_KEY" --upload-id "$U_ID" --part-number "$n" \
    --body "$data" "${sum[@]}" "${U_OPTIONS[@]}"
  said=$(error_of "$ANSWER")
  [ "$said" = ok ] || return 0
  # a stored part without its tag could not be named at completion, and would drop out of the object unseen
  etag=$(required .ETag "$ANSWER")
  jq -cn --argjson n "$n" --arg etag "$etag" --arg crc "$crc" \
    '{PartNumber: $n, ETag: $etag} + (if $crc == "" then {} else {ChecksumCRC32C: $crc} end)' >>"$CTX/pending/$1/parts"
}

# complete_upload <name> <label>
complete_upload() {
  upload_of "$1" || return 0
  op "$2/complete" s3api complete-multipart-upload --bucket "$U_BUCKET" --key "$U_KEY" --upload-id "$U_ID" \
    --multipart-upload "$(jq -cs '{Parts: .}' "$CTX/pending/$1/parts")"
}

# multipart <bucket> <key> <noise|text> <seed> <ssec key or -> <crc: 0|1> "<sizes>" [options of the create...]
multipart() {
  local name="done-$1-${2//\//-}" label="mp/$1/$2" size
  start_upload "$name" "$label" "$1" "$2" "$3" "$4" "$5" "$6" "${@:8}"
  for size in $7; do add_part "$name" "$label" "$size"; done
  complete_upload "$name" "$label"
  [ ! -f "$CTX/pending/$name/upload" ] || mv "$CTX/pending/$name/upload" "$CTX/pending/$name/completed"
}

# --- the first writer -------------------------------------------------------------------------------------------------

data_plain() {
  local key n seed algorithm t
  mk plain
  while read -r key n seed; do
    put plain "$key" "$(noise "$n" "$seed")"
  done <<EOF
zero 0 1
small-100 100 2
inline-100k $((100 * 1024)) 3
large-300k.bin $((300 * 1024)) 4
block-1m-plus1 $((MIB + 1)) 5
large-3m $((3 * MIB + 17)) 6
EOF
  put plain folder/ "$(literal '')"
  put plain folder/nested/file.bin "$(noise 5000 7)"
  put plain "uni/ünï/コード/файл" "$(literal 'unicode key')"
  put plain "sp ace+plus%25pct&amp=eq" "$(literal 'special key')"
  put plain meta "$(literal metadata)" --metadata color=blue,n=1 --content-type application/x-bed --cache-control max-age=60 \
    --content-disposition 'attachment; filename="x"' --content-language en --expires 2031-01-02T03:04:05Z
  put plain tagged "$(literal tagged)" --tagging 'k1=v1&k2=v%202'
  put plain rrs "$(noise $((200 * 1024)) 8)" --storage-class REDUCED_REDUNDANCY
  for algorithm in CRC32 SHA1 SHA256; do
    put plain "sum-${algorithm,,}" "$(noise 2000 9)" --checksum-algorithm "$algorithm"
  done
  put plain sum-crc32c "$(noise 2000 9)" --checksum-crc32-c "$(crc32c_b64 "$(noise 2000 9)")"
  put plain sum-crc64nvme "$(noise 2000 9)" --checksum-crc64-nvme "$(crc64nvme_b64 "$(noise 2000 9)")"
  multipart plain mp-done noise 50 - 0 "$((5 * MIB)) $((5 * MIB)) 1000" --metadata kind=mp --content-type application/x-mp
  multipart plain mp-sum noise 50 - 1 "$((5 * MIB)) 100" --checksum-algorithm CRC32C
  for t in "${TURNS[@]}"; do
    put plain "doomed-$t" "$(literal 'to be deleted')"
    put plain "retag-$t" "$(noise $((200 * 1024)) 10)" --tagging a=1
    open_upload "complete-$t" plain "pend-complete-$t" noise 60 - 1 $((5 * MIB))
    open_upload "abort-$t" plain "pend-abort-$t" noise 70 - 1 $((5 * MIB))
  done
  open_upload extend plain pend-extend noise 80 - 1 $((5 * MIB))
  open_upload left plain pend-left noise 90 - 2 $((5 * MIB))
}

# open_upload <name> <bucket> <key> <noise|text> <seed> <ssec key or -> <parts> <size> [options of the create...]
open_upload() {
  local name=$1 i
  start_upload "$name" "pend/$name" "$2" "$3" "$4" "$5" "$6" 0 "${@:9}"
  for ((i = 0; i < $7; i++)); do add_part "$name" "pend/$name" "$8"; done
  [ ! -f "$CTX/pending/$name/upload" ] || echo "$name" >>"$CTX/open"
}

version_of() { field .VersionId; }

data_versions() {
  local i t
  mk ver
  versioned ver
  for i in 0 1 2; do put ver obj1 "$(noise $((100 + i)) $((100 + i)))" --metadata "gen=$i"; done
  put ver big "$(noise $((300 * 1024)) 110)"
  put ver big "$(noise $((400 * 1024)) 111)"
  op delete/ver/big s3api delete-object --bucket ver --key big
  multipart ver mpver noise 120 - 0 "$((5 * MIB)) 4321"
  put ver mpver "$(literal 'second version of the multipart key')"
  for t in "${TURNS[@]}"; do
    : >"$CTX/versions/hist-$t"
    for i in 0 1 2; do
      put ver "hist-$t" "$(noise $((60 + i)) $((130 + i)))"
      printf '%s\n' "$(version_of)" >>"$CTX/versions/hist-$t"
    done
    put ver "undelete-$t" "$(literal 'hidden by a marker')"
    op "delete/ver/undelete-$t" s3api delete-object --bucket ver --key "undelete-$t"
    version_of >"$CTX/versions/undelete-$t"
    put ver "markme-$t" "$(literal 'gets a marker later')"
  done

  mk nullver
  put nullver k "$(literal 'before versioning (null version)')"
  versioned nullver
  put nullver k "$(literal 'after enabling')"
  versioned nullver Suspended
  put nullver k "$(literal 'suspended: null overwrite')"
  put nullver k2 "$(noise $((200 * 1024)) 140)"
}

data_locking() {
  local t
  mk lock --object-lock-enabled-for-bucket
  op lock/config s3api put-object-lock-configuration --bucket lock --object-lock-configuration \
    '{"ObjectLockEnabled":"Enabled","Rule":{"DefaultRetention":{"Mode":"GOVERNANCE","Days":1}}}'
  put lock default "$(literal 'default retention')"
  put lock compliance "$(literal compliance)" --object-lock-mode COMPLIANCE --object-lock-retain-until-date 2031-06-01T00:00:00Z
  for t in "${TURNS[@]}"; do
    put lock "hold-$t" "$(noise $((200 * 1024)) 150)" --object-lock-legal-hold-status ON
  done
}

data_encrypted() {
  local t ssec
  ssec_options "$SSEC_KEY"
  ssec=("${SSEC[@]}")
  mk enc
  put enc ssec-small "$(literal 'customer key payload')" "${ssec[@]}"
  put enc ssec-large "$(noise $((300 * 1024)) 160)" "${ssec[@]}"
  multipart enc ssec-mp noise 170 "$SSEC_KEY" 0 "$((5 * MIB)) $((5 * MIB)) 777"
  [ "$KMS" = 1 ] || return 0
  put enc s3-small "$(literal 'managed key payload')" --server-side-encryption AES256
  put enc s3-large "$(noise $((300 * 1024)) 180)" --server-side-encryption AES256
  multipart enc s3-mp noise 190 - 0 "$((5 * MIB)) $((5 * MIB)) 777" --server-side-encryption AES256
  put enc kms-small "$(literal 'kms payload')" --server-side-encryption aws:kms --ssekms-key-id bed-key \
    --ssekms-encryption-context eyJwcm9qZWN0IjoiYmVkIn0=
  put enc kms-large "$(noise $((300 * 1024)) 200)" --server-side-encryption aws:kms
  mk defenc
  versioned defenc
  op encryption/defenc s3api put-bucket-encryption --bucket defenc --server-side-encryption-configuration \
    '{"Rules":[{"ApplyServerSideEncryptionByDefault":{"SSEAlgorithm":"AES256"}}]}'
  put defenc by-default "$(literal 'encrypted by the bucket default')"
  for t in "${TURNS[@]}"; do
    open_upload "s3-$t" enc "pend-s3-$t" noise 210 - 1 $((5 * MIB)) --server-side-encryption AES256
    open_upload "ssec-$t" enc "pend-ssec-$t" noise 220 "$SSEC_KEY" 1 $((5 * MIB))
  done
}

data_compressed() {
  local t
  mk comp
  put comp tiny.txt "$(text 100 1)"
  put comp mid.txt "$(text $((200 * 1024)) 2)" --content-type text/plain
  put comp indexed.log "$(text $((20 * MIB)) 3)" # above 8 MiB the stream carries a seek index
  put comp bymime "$(text $((100 * 1024)) 4)" --content-type text/csv
  multipart comp mp.txt text 230 - 0 "$((9 * MIB)) $((5 * MIB)) 4000"
  ssec_options "$SSEC_KEY"
  put comp ssec.txt "$(text $((300 * 1024)) 5)" "${SSEC[@]}"
  if [ "$KMS" = 1 ]; then
    put comp s3.txt "$(text $((300 * 1024)) 6)" --server-side-encryption AES256
    multipart comp mp-s3.txt text 240 - 0 "$((9 * MIB)) $((5 * MIB))" --server-side-encryption AES256
  fi
  for t in "${TURNS[@]}"; do open_upload "comp-$t" comp "pend-$t.txt" text 250 - 1 $((9 * MIB)); done
}

data_settings() {
  local t
  mk cfg
  versioned cfg
  op policy/cfg s3api put-bucket-policy --bucket cfg --policy "$(public_read cfg public/)"
  op tagging/cfg s3api put-bucket-tagging --bucket cfg --tagging "$(tag_set team bed)"
  op lifecycle/cfg s3api put-bucket-lifecycle-configuration --bucket cfg --lifecycle-configuration '{"Rules":[
    {"ID":"expire","Status":"Enabled","Filter":{"Prefix":"logs/"},"Expiration":{"Days":3650},
     "NoncurrentVersionExpiration":{"NoncurrentDays":3000}},
    {"ID":"marker","Status":"Enabled","Filter":{"Prefix":"d/"},"Expiration":{"ExpiredObjectDeleteMarker":true}},
    {"ID":"off","Status":"Disabled","Filter":{"Tag":{"Key":"k","Value":"v"}},"Expiration":{"Days":10}}]}'
  op notification/cfg s3api put-bucket-notification-configuration --bucket cfg --notification-configuration "$(
    jq -cn --arg arn "$WEBHOOK_ARN" '{QueueConfigurations: [{Id: "n1", QueueArn: $arn, Events: ["s3:ObjectCreated:*"],
      Filter: {Key: {FilterRules: [{Name: "prefix", Value: "events/"}]}}}]}')"
  op cors/cfg s3api put-bucket-cors --bucket cfg --cors-configuration \
    '{"CORSRules":[{"AllowedMethods":["GET"],"AllowedOrigins":["*"]}]}'
  put cfg public/hello "$(literal 'anonymous may read this')"
  put cfg private "$(literal 'anonymous may not')"
  mk empty
  for t in "${TURNS[@]}"; do
    mk "gone-$t"
    mk "unpolicy-$t"
    op "policy/unpolicy-$t" s3api put-bucket-policy --bucket "unpolicy-$t" --policy "$(public_read "unpolicy-$t" '')"
  done
}

DATA_GROUPS=(plain versions locking encrypted compressed settings)

# data_group <name>: one group of the data set, its operations in a list of their own
data_group() {
  local since=${EPOCHREALTIME/./} OPS="$OPS.$1"
  : >"$OPS"
  "data_$1"
  PHASES="$OPS.time" took "${TURN:-} data group: $1" "$since"
}

# the groups write to buckets of their own, so they run side by side; their operations and times are listed in the order
# of the groups, whatever order they ran in. Each runs in a process group of its own, so that a case that fails can stop
# it with all it started (stop_writers)
write_initial() {
  local group pids=()
  mkdir -p "$CTX/pending" "$CTX/versions"
  : >"$CTX/open"
  for group in "${DATA_GROUPS[@]}"; do
    set -m
    data_group "$group" </dev/null &
    set +m
    pids+=($!)
  done
  wait_all "${pids[@]}"
  for group in "${DATA_GROUPS[@]}"; do
    cat "$OPS.$group" >>"$OPS"
    cat "$OPS.$group.time" >>"${PHASES:-/dev/null}"
    rm "$OPS.$group" "$OPS.$group.time"
  done
}

# --- on top of what the other server wrote ----------------------------------------------------------------------------

# modify <turn>
modify() {
  local t=$1 seed=400 name ids=() year=2033
  if [ "$t" = b ]; then seed=300 year=2032; fi
  # objects the other server wrote: overwrite, delete, retag, copy, metadata rewrite
  put plain small-100 "$(noise 100 "$seed")"
  put plain "new-$t" "$(noise $((300 * 1024)) $((seed + 1)))"
  op delete/doomed s3api delete-object --bucket plain --key "doomed-$t"
  op retag s3api put-object-tagging --bucket plain --key "retag-$t" --tagging "$(tag_set by "$t")"
  op copy/mp s3api copy-object --bucket plain --key "copy-mp-$t" --copy-source plain/mp-done
  op copy/inline s3api copy-object --bucket plain --key "copy-inline-$t" --copy-source plain/inline-100k
  op copy/self-meta s3api copy-object --bucket plain --key meta --copy-source plain/meta --metadata-directive REPLACE \
    --metadata "rewritten=$t" --content-type text/x-bed
  multipart plain "mp-by-$t" noise $((seed + 2)) - 0 "$((5 * MIB)) 123"

  # uploads the other server left open
  add_part "complete-$t" pend/complete 3000
  complete_upload "complete-$t" pend/complete
  if upload_of "abort-$t"; then
    op pend/abort s3api abort-multipart-upload --bucket "$U_BUCKET" --key "$U_KEY" --upload-id "$U_ID"
  fi
  add_part extend pend/extend $((5 * MIB))
  [ "$t" != a ] || complete_upload extend pend/extend
  for name in "s3-$t" "ssec-$t" "comp-$t"; do
    add_part "$name" "pend/$name" 4000
    complete_upload "$name" "pend/$name"
  done

  # versions and delete markers
  put ver obj1 "$(noise 200 $((seed + 3)))"
  op delete/marker s3api delete-object --bucket ver --key "markme-$t"
  [ ! -f "$CTX/versions/hist-$t" ] || mapfile -t ids <"$CTX/versions/hist-$t"
  [ -z "${ids[1]:-}" ] || op delete/version s3api delete-object --bucket ver --key "hist-$t" --version-id "${ids[1]}"
  [ -z "${ids[0]:-}" ] ||
    op tag/old-version s3api put-object-tagging --bucket ver --key "hist-$t" --version-id "${ids[0]}" --tagging "$(tag_set old "$t")"
  name=$(cat "$CTX/versions/undelete-$t" 2>/dev/null) || name=
  [ -z "$name" ] || op delete/delete-marker s3api delete-object --bucket ver --key "undelete-$t" --version-id "$name"
  put nullver k "$(literal "null version rewritten by $t")"

  # object lock
  op lock/hold-off s3api put-object-legal-hold --bucket lock --key "hold-$t" --legal-hold Status=OFF
  op lock/extend s3api put-object-retention --bucket lock --key compliance --retention \
    "{\"Mode\":\"COMPLIANCE\",\"RetainUntilDate\":\"$year-06-01T00:00:00Z\"}"
  put lock "new-$t" "$(literal retained)" --object-lock-mode GOVERNANCE --object-lock-retain-until-date 2031-01-01T00:00:00Z

  # encryption and compression
  ssec_options "$SSEC_KEY"
  put enc "ssec-new-$t" "$(noise $((200 * 1024)) $((seed + 4)))" "${SSEC[@]}"
  ssec_options "$SSEC_KEY2"
  op copy/rotate-key s3api copy-object --bucket enc --key "ssec2-rotated-$t" --copy-source enc/ssec-large \
    --copy-source-sse-customer-algorithm AES256 --copy-source-sse-customer-key "$SSEC_KEY" "${SSEC[@]}"
  if [ "$KMS" = 1 ]; then
    put enc "s3-new-$t" "$(noise $((200 * 1024)) $((seed + 5)))" --server-side-encryption AES256
    put enc "kms-new-$t" "$(literal "kms again $t")" --server-side-encryption aws:kms
    op copy/s3 s3api copy-object --bucket enc --key "s3-copy-$t" --copy-source enc/s3-mp --server-side-encryption AES256
    put defenc by-default "$(literal "new version by $t")"
  fi
  put comp "new-$t.txt" "$(text $((10 * MIB)) $((seed + 6)))"
  op copy/compressed s3api copy-object --bucket comp --key "copy-$t.bin" --copy-source comp/indexed.log

  # bucket settings
  op tagging/cfg s3api put-bucket-tagging --bucket cfg --tagging "$(tag_set team "bed-$t")"
  op policy/cfg s3api put-bucket-policy --bucket cfg --policy "$(public_read cfg public/)"
  op policy/delete s3api delete-bucket-policy --bucket "unpolicy-$t"
  op bucket/delete s3api delete-bucket --bucket "gone-$t"
  mk "made-by-$t"
  op versioning/made s3api put-bucket-versioning --bucket "made-by-$t" --versioning-configuration Status=Enabled
  op lifecycle/made s3api put-bucket-lifecycle-configuration --bucket "made-by-$t" --lifecycle-configuration \
    "{\"Rules\":[{\"ID\":\"r-$t\",\"Status\":\"Enabled\",\"Filter\":{\"Prefix\":\"x/\"},\"Expiration\":{\"Days\":3650}}]}"
  put "made-by-$t" first "$(literal 'object in a bucket created in a later turn')"
  put cfg "events/after-$t" "$(literal 'matches the notification rule')"
}

# --- identities, policies and stored settings of the admin API --------------------------------------------------------

# adm <label> <admin function> [arguments...]: as op, for the admin API
adm() {
  local label=$1 said code=0
  shift
  # a refusal of the admin API is a finding: the functions called here say themselves what ends them
  said=$("$@" 2>&1 >/dev/null) || code=$?
  if [ "$code" = 0 ]; then
    result "$label" ok
  else
    said=${said//[$'\t\n']/ }
    result "$label" "error: ${said:0:160}"
  fi
}
# remember <users|groups|policies|svcs|quotas> <name>
remember() { grep_line "$2" "$CTX/$1" || echo "$2" >>"$CTX/$1"; }
grep_line() { [ -f "$2" ] && awk -v want="$1" '$0 == want { found = 1; exit } END { exit !found }' "$2"; }
credential() { printf '%s\t%s\n' "$1" "$2" >>"$CTX/creds"; }

new_user() {
  adm "admin/user/$1" admin_user_add "$1" "$1-secret"
  remember users "$1"
  credential "user $1" "$1:$1-secret"
}
# new_svc <parent> <access key> [policy]
new_svc() {
  adm "admin/svc/$2" admin_svc_add "$1" "$2" "${2,,}-secret" "${3:-}"
  remember svcs "$2"
  credential "svc $2" "$2:${2,,}-secret"
}
# sts <label> <access key> <secret>
sts() {
  local said access secret token
  ANSWER=$(api "$ENDPOINT" "$2:$3" sts assume-role --role-arn arn:aws:iam::0:role/unused --role-session-name bed \
    --duration-seconds 43200)
  said=$(error_of "$ANSWER")
  result "admin/sts/$1" "$said"
  [ "$said" = ok ] || return 0
  access=$(required .Credentials.AccessKeyId "$ANSWER")
  secret=$(required .Credentials.SecretAccessKey "$ANSWER")
  token=$(required .Credentials.SessionToken "$ANSWER")
  credential "sts $1" "$access:$secret:$token"
}

admin_initial() {
  local name actions t i moved= said class
  while read -r name actions; do
    adm "admin/policy/$name" admin_policy_set "$name" "$(policy_of "$actions" 'arn:aws:s3:::*')"
    remember policies "$name"
  done <<EOF
bed-read s3:GetObject,s3:ListAllMyBuckets
bed-write s3:PutObject
bed-shared s3:GetObject
EOF
  for name in alice bruno carol toggle-b toggle-a doomed-b doomed-a; do new_user "$name"; done
  adm admin/attach/alice admin_attach bed-read user alice
  adm admin/attach/bruno admin_attach bed-write user bruno
  for name in toggle-b toggle-a doomed-b doomed-a; do adm "admin/attach/$name" admin_attach bed-shared user "$name"; done
  adm admin/group admin_group_add bed-team carol
  remember groups bed-team
  adm admin/group/attach admin_attach bed-read group bed-team
  adm admin/group-off admin_group_add bed-off bruno
  remember groups bed-off
  adm admin/group-off/disable admin_group_status bed-off off
  new_svc alice SVCALICE00001
  new_svc alice SVCNARROW0001 "$(policy_of s3:ListAllMyBuckets 'arn:aws:s3:::*')"
  for t in "${TURNS[@]}"; do new_svc alice "SVCDOOMED${t^^}001"; done
  sts alice alice alice-secret
  sts root "$ROOT_USER" "$ROOT_PASSWORD"

  mk quota
  adm admin/quota admin_quota_set quota $((512 * MIB))
  remember quotas quota
  adm admin/config/scanner admin_config_set scanner speed=fast alert_excess_versions=77
  adm admin/config/api admin_config_set api stale_uploads_expiry=71h
  if [ "$DRIVE_COUNT" -gt 1 ]; then
    adm admin/config/storage_class admin_config_set storage_class rrs=EC:1
    put plain rrs-configured "$(noise $((200 * 1024)) 11)" --storage-class REDUCED_REDUNDANCY
  fi

  # a remote tier with one transitioned object, and a replication target: records a server must carry over unchanged
  adm admin/tier admin_tier_add "$TIER" "https://$HELPER_HOST" "$ROOT_USER" "$ROOT_PASSWORD" tierdst
  mk tiered
  op lifecycle/tiered s3api put-bucket-lifecycle-configuration --bucket tiered --lifecycle-configuration \
    "{\"Rules\":[{\"ID\":\"away\",\"Status\":\"Enabled\",\"Filter\":{\"Prefix\":\"t/\"},\"Transitions\":[{\"Days\":0,\"StorageClass\":\"$TIER\"}]}]}"
  put tiered t/moved "$(noise $((2 * MIB)) 12)"
  put tiered stays "$(noise 1000 13)"
  for ((i = 0; i < 60; i++)); do
    ANSWER=$(api "$ENDPOINT" "$ROOT" s3api head-object --bucket tiered --key t/moved)
    said=$(error_of "$ANSWER")
    class=$(field .StorageClass)
    if [ "$said" != ok ] || [ "$class" = "$TIER" ]; then
      moved=1
      break
    fi
    sleep 1
  done
  [ -n "$moved" ] || result tier/transition "the object did not move to the tier within 60 s"
  mk repl
  versioned repl
  adm admin/replication admin_replication_add repl "$HELPER_HOST" "$ROOT_USER" "$ROOT_PASSWORD" repldst
  put repl replicated "$(literal 'has a replication status')"
  sleep 3
}

# admin_modify <turn>
admin_modify() {
  local t=$1 actions=s3:GetObject,s3:PutObject speed=slowest size=700 status=off access secret
  if [ "$t" = a ]; then actions=s3:GetObject; else speed=slow size=600 status=on; fi
  new_user "made-$t"
  adm admin/policy/new admin_policy_set "bed-by-$t" "$(policy_of s3:GetObject,s3:PutObject 'arn:aws:s3:::cfg/*')"
  remember policies "bed-by-$t"
  adm admin/attach/new admin_attach "bed-by-$t" user "made-$t"
  adm admin/user/disable admin_user_status "toggle-$t" off
  adm admin/user/remove admin_user_remove "doomed-$t"
  adm admin/group/member admin_group_add bed-team "made-$t"
  adm admin/group-off/enable admin_group_status bed-off "$status"
  adm admin/svc/remove admin_svc_remove "SVCDOOMED${t^^}001"
  new_svc "made-$t" "SVCMADE${t^^}00001"
  sts "made-$t" "made-$t" "made-$t-secret"
  adm admin/policy/update admin_policy_set bed-shared "$(policy_of "$actions" 'arn:aws:s3:::*')"
  read -r access secret <<<"${TIER_ACCOUNTS[$t]}"
  adm admin/tier-edit admin_tier_edit "$TIER" "$access" "$secret" # changes what is stored
  adm admin/quota admin_quota_set quota $((size * MIB))
  adm admin/config/scanner admin_config_set scanner "speed=$speed" alert_excess_versions=88
  sleep 2
}
