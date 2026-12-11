#!/bin/bash
# Scenarios 2, 3, 4, 7 with the real aws-cli v2 (default flexible checksums => aws-chunked bodies with trailers).
# Runs inside the amazon/aws-cli image (see lib.sh sm_aws). Env: EP (endpoint), SSE=1 when the server has a static KMS key.
set -u
PASS=0; FAIL=0
aws() { command aws --endpoint-url "$EP" "$@"; }
export -f aws; export EP
ok() { echo "PASS $1"; PASS=$((PASS+1)); }
bad() { echo "FAIL $1 :: $2"; FAIL=$((FAIL+1)); }
t() { local n="$1" o; shift; if o=$("$@" 2>&1); then ok "$n"; else bad "$n" "$(echo "$o" | tail -3 | tr '\n' ' ')"; fi; }
eq() { [ "$2" = "$3" ] && ok "$1" || bad "$1" "got [$2] want [$3]"; }
sum() { sha256sum "$1" | cut -d' ' -f1; }
W=/tmp/w; rm -rf $W; mkdir -p $W/dl; cd $W
B=smoke-main
echo "aws-cli: $(command aws --version 2>&1)"
for sz in 1024 5242880 67108864 104857600; do head -c $sz /dev/urandom > f$sz; done

# --- 2. bucket + object basics
t mb aws s3 mb s3://$B
for sz in 1024 5242880 67108864; do
  t "put-object-$sz" aws s3api put-object --bucket $B --key o$sz --body f$sz
  t "get-object-$sz" aws s3api get-object --bucket $B --key o$sz dl/o$sz
  eq "roundtrip-$sz" "$(sum dl/o$sz)" "$(sum f$sz)"
done
H=$(aws s3api head-object --bucket $B --key o5242880 --query ContentLength --output text 2>&1)
eq head-object-length "$H" 5242880
t get-range aws s3api get-object --bucket $B --key o5242880 --range bytes=1000-4095 dl/range
eq range-bytes "$(sum dl/range)" "$(tail -c +1001 f5242880 | head -c 3096 | sha256sum | cut -d' ' -f1)"
t get-range-suffix aws s3api get-object --bucket $B --key o5242880 --range bytes=-100 dl/rsuf
eq range-suffix "$(sum dl/rsuf)" "$(tail -c 100 f5242880 | sha256sum | cut -d' ' -f1)"
t copy-object aws s3api copy-object --bucket $B --key copy1 --copy-source $B/o5242880
t get-copy aws s3api get-object --bucket $B --key copy1 dl/copy1
eq copy-roundtrip "$(sum dl/copy1)" "$(sum f5242880)"
t s3-cp-copy aws s3 cp s3://$B/o1024 s3://$B/dir/a/copy2
t copy-replace aws s3api copy-object --bucket $B --key copy3 --copy-source $B/o1024 --metadata-directive REPLACE --metadata k=v --content-type text/x-copy
eq copy-replace-metadata "$(aws s3api head-object --bucket $B --key copy3 --query Metadata.k --output text)" v
eq copy-replace-content-type "$(aws s3api head-object --bucket $B --key copy3 --query ContentType --output text)" text/x-copy
t copy-checksum aws s3api copy-object --bucket $B --key copy4 --copy-source $B/o1024 --checksum-algorithm CRC32C
t s3-cp-copy-metadata aws s3 cp s3://$B/o1024 s3://$B/dir/a/copy5 --metadata-directive REPLACE --metadata a=b
eq s3-cp-copy-metadata-value "$(aws s3api head-object --bucket $B --key dir/a/copy5 --query Metadata.a --output text)" b
t copy-self-refused bash -c "! aws s3api copy-object --bucket $B --key o1024 --copy-source $B/o1024"
t copy-missing-source bash -c "! aws s3api copy-object --bucket $B --key copy6 --copy-source $B/no-such-key"
for i in 1 2 3 4 5 6 7; do echo "k$i" | aws s3 cp - s3://$B/lst/p$((i%2))/k$i >/dev/null 2>&1; done
PFX=$(aws s3api list-objects-v2 --bucket $B --prefix lst/ --delimiter / --query 'CommonPrefixes[].Prefix' --output text | tr '\t' ' ')
eq list-prefix-delim "$PFX" "lst/p0/ lst/p1/"
N=$(aws s3api list-objects-v2 --bucket $B --prefix lst/ --query 'length(Contents)' --output text)
eq list-count "$N" 7
# continuation: pages of 3
TOK=""; GOT=0; PAGES=0
while :; do
  if [ -z "$TOK" ]; then R=$(aws s3api list-objects-v2 --bucket $B --prefix lst/ --max-keys 3 --no-paginate --output json)
  else R=$(aws s3api list-objects-v2 --bucket $B --prefix lst/ --max-keys 3 --no-paginate --continuation-token "$TOK" --output json); fi
  n=$(echo "$R" | grep -c '"Key"')
  GOT=$((GOT+n)); PAGES=$((PAGES+1))
  TOK=$(echo "$R" | grep -o '"NextContinuationToken": *"[^"]*"' | sed 's/.*: *"//;s/"$//')
  [ -z "$TOK" ] && break; [ $PAGES -gt 10 ] && break
done
eq list-continuation "$GOT/$PAGES" "7/3"
t list-versions aws s3api list-object-versions --bucket $B --prefix lst/
t delete-object aws s3api delete-object --bucket $B --key copy1
t head-deleted bash -c "! aws s3api head-object --bucket $B --key copy1"
t delete-objects aws s3api delete-objects --bucket $B --delete 'Objects=[{Key=lst/p0/k2},{Key=lst/p0/k4},{Key=nonexistent}]'
N=$(aws s3api list-objects-v2 --bucket $B --prefix lst/ --query 'length(Contents)' --output text); eq list-after-delete "$N" 5

# --- 3. multipart through aws s3 cp (100 MiB) + abort
t s3-cp-100MiB aws s3 cp f104857600 s3://$B/big100
t s3-cp-get-100MiB aws s3 cp s3://$B/big100 dl/big100
eq multipart-roundtrip "$(sum dl/big100)" "$(sum f104857600)"
t s3-cp-64MiB-mp aws s3 cp f67108864 s3://$B/mp64
UID1=$(aws s3api create-multipart-upload --bucket $B --key abortme --query UploadId --output text)
t upload-part aws s3api upload-part --bucket $B --key abortme --upload-id "$UID1" --part-number 1 --body f5242880
t list-mpu bash -c "aws s3api list-multipart-uploads --bucket $B --query 'Uploads[].UploadId' --output text | grep -q $UID1"
t list-parts aws s3api list-parts --bucket $B --key abortme --upload-id "$UID1"
t abort-mpu aws s3api abort-multipart-upload --bucket $B --key abortme --upload-id "$UID1"
t mpu-gone bash -c "! aws s3api list-multipart-uploads --bucket $B --query 'Uploads[].UploadId' --output text | grep -q $UID1"
t s3-sync aws s3 sync dl s3://$B/synced/
t s3-rm-recursive aws s3 rm s3://$B/synced/ --recursive

# --- 4. versioning, tagging, policy, presign
V=smoke-ver
t mb-ver aws s3 mb s3://$V
t versioning-on aws s3api put-bucket-versioning --bucket $V --versioning-configuration Status=Enabled
echo one | aws s3 cp - s3://$V/k >/dev/null; echo two | aws s3 cp - s3://$V/k >/dev/null
NV=$(aws s3api list-object-versions --bucket $V --prefix k --query 'length(Versions)' --output text); eq versions-two "$NV" 2
OLD=$(aws s3api list-object-versions --bucket $V --prefix k --query 'Versions[?IsLatest==`false`].VersionId' --output text)
t get-old-version aws s3api get-object --bucket $V --key k --version-id "$OLD" dl/old
eq old-version-body "$(cat dl/old)" one
t delete-latest aws s3api delete-object --bucket $V --key k
DM=$(aws s3api list-object-versions --bucket $V --prefix k --query 'length(DeleteMarkers)' --output text); eq delete-marker "$DM" 1
t get-deleted-404 bash -c "! aws s3api get-object --bucket $V --key k dl/x"
t versioning-suspend aws s3api put-bucket-versioning --bucket $V --versioning-configuration Status=Suspended
GV=$(aws s3api get-bucket-versioning --bucket $V --query Status --output text); eq versioning-status "$GV" Suspended
t put-tagging aws s3api put-object-tagging --bucket $B --key o1024 --tagging 'TagSet=[{Key=a,Value=1},{Key=b,Value=2}]'
TG=$(aws s3api get-object-tagging --bucket $B --key o1024 --query 'length(TagSet)' --output text); eq get-tagging "$TG" 2
t put-with-tagging aws s3api put-object --bucket $B --key tagged --body f1024 --tagging 'x=y&z=w'
TG=$(aws s3api get-object-tagging --bucket $B --key tagged --query 'TagSet[?Key==`z`].Value' --output text); eq tagged-put "$TG" w
t del-tagging aws s3api delete-object-tagging --bucket $B --key o1024
TG=$(aws s3api get-object-tagging --bucket $B --key o1024 --query 'length(TagSet)' --output text); eq del-tagging-empty "$TG" 0
# object lock through aws-cli: retention, legal hold, delete refusals, governance bypass, DeleteObjects quiet and errors
L=smoke-lock
t mb-lock aws s3api create-bucket --bucket $L --object-lock-enabled-for-bucket
LV=$(aws s3api put-object --bucket $L --key held --body f1024 --query VersionId --output text)
t put-retention aws s3api put-object-retention --bucket $L --key held --version-id "$LV" --retention 'Mode=GOVERNANCE,RetainUntilDate=2099-01-01T00:00:00Z'
RM=$(aws s3api get-object-retention --bucket $L --key held --version-id "$LV" --query Retention.Mode --output text); eq retention-mode "$RM" GOVERNANCE
t delete-locked-refused bash -c "! aws s3api delete-object --bucket $L --key held --version-id $LV"
DE=$(aws s3api delete-objects --bucket $L --delete "Objects=[{Key=held,VersionId=$LV}]" --query 'Errors[0].Code' --output text); eq delete-objects-locked-error "$DE" InvalidRequest
t delete-bypass-governance aws s3api delete-object --bucket $L --key held --version-id "$LV" --bypass-governance-retention
LV=$(aws s3api put-object --bucket $L --key hold2 --body f1024 --query VersionId --output text)
t put-legal-hold aws s3api put-object-legal-hold --bucket $L --key hold2 --version-id "$LV" --legal-hold Status=ON
HS=$(aws s3api get-object-legal-hold --bucket $L --key hold2 --version-id "$LV" --query LegalHold.Status --output text); eq legal-hold-status "$HS" ON
t delete-held-refused bash -c "! aws s3api delete-object --bucket $L --key hold2 --version-id $LV"
t legal-hold-off aws s3api put-object-legal-hold --bucket $L --key hold2 --version-id "$LV" --legal-hold Status=OFF
t delete-after-hold-off aws s3api delete-object --bucket $L --key hold2 --version-id "$LV"
for k in q1 q2 q3; do aws s3api put-object --bucket $B --key quiet/$k --body f1024 >/dev/null; done
QD=$(aws s3api delete-objects --bucket $B --delete 'Objects=[{Key=quiet/q1},{Key=quiet/q2},{Key=quiet/q3}],Quiet=true' --query 'length(Deleted || `[]`)' --output text); eq delete-objects-quiet "$QD" 0
QN=$(aws s3api list-objects-v2 --bucket $B --prefix quiet/ --query 'length(Contents || `[]`)' --output text); eq delete-objects-quiet-removed "$QN" 0
AC=$(aws s3api get-object-acl --bucket $B --key o1024 --query 'Grants[0].Permission' --output text); eq object-acl-full-control "$AC" FULL_CONTROL
t put-object-acl-private aws s3api put-object-acl --bucket $B --key o1024 --acl private
cat > pol.json <<JSON
{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":{"AWS":["*"]},"Action":["s3:GetObject"],"Resource":["arn:aws:s3:::$B/pub/*"]}]}
JSON
t put-policy aws s3api put-bucket-policy --bucket $B --policy file://pol.json
t get-policy aws s3api get-bucket-policy --bucket $B
echo public > pub1; t put-pub aws s3 cp pub1 s3://$B/pub/x
CODE=$(curl -sk -o /dev/null -w '%{http_code}' "$EP/$B/pub/x"); eq anon-get-allowed "$CODE" 200
CODE=$(curl -sk -o /dev/null -w '%{http_code}' "$EP/$B/o1024"); eq anon-get-denied "$CODE" 403
t del-policy aws s3api delete-bucket-policy --bucket $B
CODE=$(curl -sk -o /dev/null -w '%{http_code}' "$EP/$B/pub/x"); eq anon-get-after-policy-delete "$CODE" 403
# aws:SecureTransport: anonymous reads are allowed, but denied on a connection without TLS (https answers 200, http 403)
echo secure > sec1; t put-sec aws s3 cp sec1 s3://$B/sec/x
cat > poltls.json <<JSON
{"Version":"2012-10-17","Statement":[
{"Effect":"Allow","Principal":{"AWS":["*"]},"Action":["s3:GetObject"],"Resource":["arn:aws:s3:::$B/sec/*"]},
{"Effect":"Deny","Principal":{"AWS":["*"]},"Action":["s3:GetObject"],"Resource":["arn:aws:s3:::$B/sec/*"],"Condition":{"Bool":{"aws:SecureTransport":"false"}}}]}
JSON
t put-policy-tls aws s3api put-bucket-policy --bucket $B --policy file://poltls.json
WANT=403; case "$EP" in https:*) WANT=200;; esac
CODE=$(curl -sk -o /dev/null -w '%{http_code}' "$EP/$B/sec/x"); eq anon-get-secure-transport "$CODE" $WANT
t del-policy-tls aws s3api delete-bucket-policy --bucket $B
URL=$(aws s3 presign s3://$B/o1024 --expires-in 60)
curl -sk -o dl/presigned "$URL"; eq presigned-get "$(sum dl/presigned)" "$(sum f1024)"

# --- 7. checksums, SSE-S3, lifecycle
for alg in CRC32 CRC32C SHA1 SHA256 CRC64NVME; do
  t "put-checksum-$alg" aws s3api put-object --bucket $B --key ck-$alg --body f1024 --checksum-algorithm $alg
  R=$(aws s3api head-object --bucket $B --key ck-$alg --checksum-mode ENABLED --output json 2>&1)
  echo "$R" | grep -q "Checksum$alg" && ok "head-checksum-$alg" || bad "head-checksum-$alg" "$R"
done
V1=$(aws s3api put-object --bucket $B --key ck-sha --body f5242880 --checksum-algorithm SHA256 --query ChecksumSHA256 --output text)
V2=$(sha256sum f5242880 | cut -d' ' -f1 | python3 -c 'import sys,binascii,base64;print(base64.b64encode(binascii.unhexlify(sys.stdin.read().strip())).decode())' 2>/dev/null)
[ -n "$V2" ] && eq checksum-sha256-value "$V1" "$V2" || ok "checksum-sha256-value(skipped:no python3)"
t put-bad-checksum bash -c "! aws s3api put-object --bucket $B --key badck --body f1024 --checksum-sha256 AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="
if [ "${SSE:-0}" = 1 ]; then
  t put-sse-s3 aws s3api put-object --bucket $B --key sse1 --body f5242880 --server-side-encryption AES256
  S=$(aws s3api head-object --bucket $B --key sse1 --query ServerSideEncryption --output text); eq head-sse "$S" AES256
  t get-sse aws s3api get-object --bucket $B --key sse1 dl/sse1; eq sse-roundtrip "$(sum dl/sse1)" "$(sum f5242880)"
  t put-bucket-encryption aws s3api put-bucket-encryption --bucket $B --server-side-encryption-configuration '{"Rules":[{"ApplyServerSideEncryptionByDefault":{"SSEAlgorithm":"AES256"}}]}'
  t put-default-sse aws s3api put-object --bucket $B --key sse2 --body f1024
  S=$(aws s3api head-object --bucket $B --key sse2 --query ServerSideEncryption --output text); eq default-sse "$S" AES256
  t copy-sse-s3 aws s3api copy-object --bucket $B --key sse-copy --copy-source $B/o5242880 --server-side-encryption AES256
  t copy-sse-s3-get aws s3api get-object --bucket $B --key sse-copy dl/ssecopy; eq copy-sse-s3-roundtrip "$(sum dl/ssecopy)" "$(sum f5242880)"
  t copy-from-sse-s3 aws s3api copy-object --bucket $B --key sse-copy-plain --copy-source $B/sse1
  t copy-from-sse-s3-get aws s3api get-object --bucket $B --key sse-copy-plain dl/ssecopyplain; eq copy-from-sse-s3-roundtrip "$(sum dl/ssecopyplain)" "$(sum f5242880)"
  t sse-multipart aws s3 cp f67108864 s3://$B/sse-mp --sse AES256
  t sse-mp-get aws s3 cp s3://$B/sse-mp dl/ssemp; eq sse-mp-roundtrip "$(sum dl/ssemp)" "$(sum f67108864)"
fi
if [[ "$EP" == https* ]]; then  # SSE-C keys travel in headers: copies with customer keys run over TLS only
  K1=01234567890123456789012345678901; K2=abcdefghijklmnopqrstuvwxyzabcdef
  C1="--sse-customer-algorithm AES256 --sse-customer-key $K1"; C2="--sse-customer-algorithm AES256 --sse-customer-key $K2"
  S1="--copy-source-sse-customer-algorithm AES256 --copy-source-sse-customer-key $K1"
  t copy-to-ssec aws s3api copy-object --bucket $B --key ssec1 --copy-source $B/o5242880 $C1
  t get-ssec aws s3api get-object --bucket $B --key ssec1 $C1 dl/ssec1; eq copy-ssec-roundtrip "$(sum dl/ssec1)" "$(sum f5242880)"
  t copy-from-ssec aws s3api copy-object --bucket $B --key ssec2 --copy-source $B/ssec1 $S1
  t get-ssec-plain aws s3api get-object --bucket $B --key ssec2 dl/ssec2; eq copy-from-ssec-roundtrip "$(sum dl/ssec2)" "$(sum f5242880)"
  t copy-ssec-rotate aws s3api copy-object --bucket $B --key ssec1 --copy-source $B/ssec1 $S1 $C2
  t get-ssec-rotated aws s3api get-object --bucket $B --key ssec1 $C2 dl/ssec3; eq copy-ssec-rotate-roundtrip "$(sum dl/ssec3)" "$(sum f5242880)"
  t copy-ssec-wrong-key bash -c "! aws s3api copy-object --bucket $B --key ssec4 --copy-source $B/ssec1 $S1"
fi
cat > lc.json <<'JSON'
{"Rules":[{"ID":"expire-tmp","Status":"Enabled","Filter":{"Prefix":"tmp/"},"Expiration":{"Days":7}},{"ID":"nc","Status":"Enabled","Filter":{"Prefix":"nc/"},"NoncurrentVersionExpiration":{"NoncurrentDays":3}}]}
JSON
t put-lifecycle aws s3api put-bucket-lifecycle-configuration --bucket $B --lifecycle-configuration file://lc.json
LC=$(aws s3api get-bucket-lifecycle-configuration --bucket $B --query 'Rules[].ID' --output text | tr '\t' ' '); eq lifecycle-roundtrip "$LC" "expire-tmp nc"
t del-lifecycle aws s3api delete-bucket-lifecycle --bucket $B

# --- bucket configuration operations (cfg_*.rs): policy and its status, CORS, lifecycle, object lock, encryption, notification, replication
errcode() { local o; if o=$("$@" 2>&1); then echo OK; else echo "$o" | sed -n 's/.*An error occurred (\([A-Za-z0-9]*\)).*/\1/p' | head -1; fi; }
C=smoke-cfg
t mb-cfg aws s3 mb s3://$C
eq cfg-policy-none "$(errcode aws s3api get-bucket-policy --bucket $C)" NoSuchBucketPolicy
eq cfg-policy-status-private "$(aws s3api get-bucket-policy-status --bucket $C --query PolicyStatus.IsPublic --output text)" False
cat > pubpol.json <<JSON
{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":"*","Action":["s3:ListBucket","s3:PutObject"],"Resource":["arn:aws:s3:::$C","arn:aws:s3:::$C/*"]}]}
JSON
t cfg-put-public-policy aws s3api put-bucket-policy --bucket $C --policy file://pubpol.json
eq cfg-policy-status-public "$(aws s3api get-bucket-policy-status --bucket $C --query PolicyStatus.IsPublic --output text)" True
eq cfg-policy-roundtrip "$(aws s3api get-bucket-policy --bucket $C --query Policy --output text | grep -o 's3:PutObject' | wc -l | tr -d ' ')" 1
eq cfg-policy-malformed "$(errcode aws s3api put-bucket-policy --bucket $C --policy 'not json')" MalformedPolicy
t cfg-del-policy aws s3api delete-bucket-policy --bucket $C
cat > cors.json <<'JSON'
{"CORSRules":[{"ID":"r1","AllowedOrigins":["https://a.example"],"AllowedMethods":["GET","PUT"],"AllowedHeaders":["*"],"ExposeHeaders":["etag"],"MaxAgeSeconds":3000}]}
JSON
eq cfg-cors-none "$(errcode aws s3api get-bucket-cors --bucket $C)" NoSuchCORSConfiguration
t cfg-put-cors aws s3api put-bucket-cors --bucket $C --cors-configuration file://cors.json
eq cfg-cors-roundtrip "$(aws s3api get-bucket-cors --bucket $C --query 'CORSRules[0].[ID,MaxAgeSeconds,length(AllowedMethods)]' --output text | tr '\t' ' ')" "r1 3000 2"
t cfg-del-cors aws s3api delete-bucket-cors --bucket $C
eq cfg-cors-deleted "$(errcode aws s3api get-bucket-cors --bucket $C)" NoSuchCORSConfiguration
eq cfg-lifecycle-none "$(errcode aws s3api get-bucket-lifecycle-configuration --bucket $C)" NoSuchLifecycleConfiguration
t cfg-put-lifecycle aws s3api put-bucket-lifecycle-configuration --bucket $C --lifecycle-configuration file://lc.json
eq cfg-lifecycle-roundtrip "$(aws s3api get-bucket-lifecycle-configuration --bucket $C --query 'Rules[].ID' --output text | tr '\t' ' ')" "expire-tmp nc"
t cfg-del-lifecycle aws s3api delete-bucket-lifecycle --bucket $C
O=smoke-cfg-lock
t cfg-mb-lock aws s3api create-bucket --bucket $O --object-lock-enabled-for-bucket
LOCK='{"ObjectLockEnabled":"Enabled","Rule":{"DefaultRetention":{"Mode":"GOVERNANCE","Days":1}}}'
t cfg-put-lock aws s3api put-object-lock-configuration --bucket $O --object-lock-configuration "$LOCK"
eq cfg-lock-roundtrip "$(aws s3api get-object-lock-configuration --bucket $O --query 'ObjectLockConfiguration.Rule.DefaultRetention.[Mode,Days]' --output text | tr '\t' ' ')" "GOVERNANCE 1"
eq cfg-lock-not-allowed "$(errcode aws s3api put-object-lock-configuration --bucket $C --object-lock-configuration "$LOCK")" InvalidBucketState
eq cfg-lock-none "$(errcode aws s3api get-object-lock-configuration --bucket $C)" ObjectLockConfigurationNotFoundError
eq cfg-encryption-none "$(errcode aws s3api get-bucket-encryption --bucket $C)" ServerSideEncryptionConfigurationNotFoundError
t cfg-put-encryption aws s3api put-bucket-encryption --bucket $C --server-side-encryption-configuration '{"Rules":[{"ApplyServerSideEncryptionByDefault":{"SSEAlgorithm":"AES256"}}]}'
eq cfg-encryption-roundtrip "$(aws s3api get-bucket-encryption --bucket $C --query 'ServerSideEncryptionConfiguration.Rules[0].ApplyServerSideEncryptionByDefault.SSEAlgorithm' --output text)" AES256
t cfg-del-encryption aws s3api delete-bucket-encryption --bucket $C
t cfg-put-notification-empty aws s3api put-bucket-notification-configuration --bucket $C --notification-configuration '{}'
t cfg-get-notification aws s3api get-bucket-notification-configuration --bucket $C
eq cfg-notification-unknown-target "$(errcode aws s3api put-bucket-notification-configuration --bucket $C --notification-configuration '{"QueueConfigurations":[{"QueueArn":"arn:s3lite:sqs::1:webhook","Events":["s3:ObjectCreated:*"]}]}')" InvalidArgument
REPL='{"Role":"arn:s3lite:replication::none:dest","Rules":[{"Status":"Enabled","Priority":1,"Filter":{"Prefix":""},"DeleteMarkerReplication":{"Status":"Disabled"},"Destination":{"Bucket":"arn:aws:s3:::dest"}}]}'
eq cfg-replication-none "$(errcode aws s3api get-bucket-replication --bucket $C)" ReplicationConfigurationNotFoundError
eq cfg-replication-needs-versioning "$(errcode aws s3api put-bucket-replication --bucket $C --replication-configuration "$REPL")" InvalidRequest

# --- cleanup of buckets
t rb-force aws s3 rb s3://$B --force
echo "SUMMARY pass=$PASS fail=$FAIL"
[ $FAIL = 0 ]
