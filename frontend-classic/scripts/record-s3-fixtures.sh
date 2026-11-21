#!/usr/bin/env bash
# Records golden fixtures of the S3 calls of the object browser from a LIVE server with `curl --aws-sigv4` (no mc).
#
#   S3LITE_ENDPOINT=http://localhost:9000 S3LITE_ROOT_USER=admin S3LITE_ROOT_PASSWORD=... frontend-classic/scripts/record-s3-fixtures.sh
#
# Creates the buckets fx-ver (versioned), fx-lock (object lock) and fx-plain on the throw-away server and writes
# src/app/adapter/fixtures/s3/*.json: {"status":..,"body":"<the XML or JSON the server answered>"} per call. Reviewed and
# committed; the unit tests read them, a test run never regenerates them.
set -euo pipefail
cd "$(dirname "$0")/.."
ENDPOINT="${S3LITE_ENDPOINT:-http://localhost:9000}"
ROOT="${S3LITE_ROOT_USER:-admin}:${S3LITE_ROOT_PASSWORD:?set S3LITE_ROOT_PASSWORD}"
OUT=src/app/adapter/fixtures

call() { # call KEY:SECRET METHOD PATH [curl args...]
  local credentials="$1" method="$2" path="$3"; shift 3
  curl -sS -m 30 --aws-sigv4 "aws:amz:us-east-1:s3" -u "$credentials" -X "$method" "$@" "$ENDPOINT$path"
}
S3OUT="$OUT/s3"
mkdir -p "$S3OUT"
sha256_base64() { printf '%s' "$1" | openssl dgst -sha256 -binary | base64; }
json_text() { sed -e 's/\\/\\\\/g' -e 's/"/\\"/g' | tr -d '\r' | awk 'BEGIN{ORS=""} NR>1{print "\\n"} {print}'; }
s3_record() { # s3_record NAME METHOD PATH [curl args...]: the status and the body of one S3 call, as JSON
  local name="$1" method="$2" path="$3"; shift 3
  local reply status body
  reply=$(call "$ROOT" "$method" "$path" -w ' [%{http_code}]' "$@" || true)
  status="${reply##* \[}"; status="${status%\]}"; body="${reply% \[*}"
  printf '{"status":%s,"body":"%s"}\n' "$status" "$(printf '%s' "$body" | json_text)" > "$S3OUT/$name.json"
  echo "s3/$name: $status"
}
s3_xml() { # s3_xml NAME METHOD PATH XML [curl args...]: a call with an XML body and the checksum header the server wants
  local name="$1" method="$2" path="$3" xml="$4"; shift 4
  s3_record "$name" "$method" "$path" -H 'content-type: application/xml' -H "x-amz-checksum-sha256: $(sha256_base64 "$xml")" -H 'x-amz-sdk-checksum-algorithm: SHA256' "$@" -d "$xml"
}
NS='xmlns="http://s3.amazonaws.com/doc/2006-03-01/"'

call "$ROOT" PUT /fx-ver >/dev/null
call "$ROOT" PUT /fx-lock -H 'x-amz-bucket-object-lock-enabled: true' >/dev/null
s3_xml versioning-enable PUT '/fx-ver?versioning' "<VersioningConfiguration $NS><Status>Enabled</Status></VersioningConfiguration>"
printf 'one' | call "$ROOT" PUT /fx-ver/docs/a.txt --data-binary @- >/dev/null
printf 'two!' | call "$ROOT" PUT /fx-ver/docs/a.txt --data-binary @- >/dev/null
printf 'bee' | call "$ROOT" PUT /fx-ver/docs/b.txt --data-binary @- >/dev/null
printf 'top' | call "$ROOT" PUT /fx-ver/top.txt --data-binary @- >/dev/null
printf 'old' | call "$ROOT" PUT /fx-ver/gone.txt --data-binary @- >/dev/null
call "$ROOT" DELETE /fx-ver/gone.txt >/dev/null
s3_record list-objects-page-1 GET '/fx-ver?list-type=2&delimiter=/&max-keys=1'
TOKEN=$(sed -n 's/.*<NextContinuationToken>\([^<]*\)<.*/\1/p' "$S3OUT/list-objects-page-1.json" | head -1)
TOKEN="${TOKEN//=/%3D}"
s3_record list-objects-page-2 GET "/fx-ver?list-type=2&delimiter=/&max-keys=5&continuation-token=$TOKEN"
s3_record list-objects-prefix GET '/fx-ver?list-type=2&delimiter=/&prefix=docs/'
s3_record list-objects-empty GET '/fx-ver?list-type=2&prefix=nothing/'
s3_record list-versions GET '/fx-ver?versions&delimiter=/'
s3_record list-versions-page-1 GET '/fx-ver?versions&prefix=docs/&max-keys=2'
s3_record list-no-such-bucket GET '/fx-missing?list-type=2'
s3_record versioning-enabled GET '/fx-ver?versioning'
call "$ROOT" PUT /fx-plain >/dev/null
s3_record versioning-unset GET '/fx-plain?versioning'
s3_record object-lock-missing GET '/fx-plain?object-lock'
s3_record object-lock-enabled GET '/fx-lock?object-lock'
s3_xml object-lock-put PUT '/fx-lock?object-lock' "<ObjectLockConfiguration $NS><ObjectLockEnabled>Enabled</ObjectLockEnabled><Rule><DefaultRetention><Mode>COMPLIANCE</Mode><Years>2</Years></DefaultRetention></Rule></ObjectLockConfiguration>"
s3_record object-lock-with-rule GET '/fx-lock?object-lock'
s3_xml object-lock-put-days PUT '/fx-lock?object-lock' "<ObjectLockConfiguration $NS><ObjectLockEnabled>Enabled</ObjectLockEnabled><Rule><DefaultRetention><Mode>GOVERNANCE</Mode><Days>3</Days></DefaultRetention></Rule></ObjectLockConfiguration>"
s3_record object-lock-with-days GET '/fx-lock?object-lock'
s3_xml object-lock-on-plain-bucket PUT '/fx-plain?object-lock' "<ObjectLockConfiguration $NS><ObjectLockEnabled>Enabled</ObjectLockEnabled></ObjectLockConfiguration>"
s3_record bucket-policy-none GET '/fx-plain?policy'
call "$ROOT" PUT '/fx-plain?policy' -H 'content-type: application/json' -d '{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":{"AWS":["*"]},"Action":["s3:GetObject"],"Resource":["arn:aws:s3:::fx-plain/*"]}]}' >/dev/null
s3_record bucket-policy GET '/fx-plain?policy'
printf 'lock' | call "$ROOT" PUT /fx-lock/lock.txt --data-binary @- >/dev/null
s3_record tagging-none GET '/fx-lock/lock.txt?tagging'
s3_xml tagging-put PUT '/fx-lock/lock.txt?tagging' "<Tagging $NS><TagSet><Tag><Key>team</Key><Value>blue</Value></Tag><Tag><Key>env</Key><Value>prod</Value></Tag></TagSet></Tagging>"
s3_record tagging GET '/fx-lock/lock.txt?tagging'
s3_xml tagging-bad-value PUT '/fx-lock/lock.txt?tagging' "<Tagging $NS><TagSet><Tag><Key>k</Key><Value>a &amp; b</Value></Tag></TagSet></Tagging>"
s3_record retention-default GET '/fx-lock/lock.txt?retention'
s3_xml retention-put PUT '/fx-lock/lock.txt?retention' "<Retention $NS><Mode>GOVERNANCE</Mode><RetainUntilDate>2027-03-04T05:06:07.000Z</RetainUntilDate></Retention>"
s3_record retention GET '/fx-lock/lock.txt?retention'
s3_xml retention-clear-refused PUT '/fx-lock/lock.txt?retention' "<Retention $NS></Retention>"
s3_xml retention-clear PUT '/fx-lock/lock.txt?retention' "<Retention $NS></Retention>" -H 'x-amz-bypass-governance-retention: true'
s3_record retention-missing GET '/fx-lock/lock.txt?retention'
s3_record legal-hold-missing GET '/fx-lock/lock.txt?legal-hold'
s3_xml legal-hold-put PUT '/fx-lock/lock.txt?legal-hold' "<LegalHold $NS><Status>ON</Status></LegalHold>"
s3_record legal-hold GET '/fx-lock/lock.txt?legal-hold'
s3_xml delete-refused POST '/fx-lock?delete' "<Delete $NS><Quiet>true</Quiet><Object><Key>lock.txt</Key><VersionId>$(call "$ROOT" GET '/fx-lock?versions' | sed -n 's/.*<VersionId>\([^<]*\)<.*/\1/p')</VersionId></Object></Delete>"
s3_xml delete-ok POST '/fx-ver?delete' "<Delete $NS><Quiet>true</Quiet><Object><Key>top.txt</Key></Object></Delete>"
s3_record delete-without-checksum POST '/fx-ver?delete' -d "<Delete $NS><Object><Key>top.txt</Key></Object></Delete>"
s3_record multipart-initiate POST '/fx-ver/mp.bin?uploads'
s3_record bucket-not-empty DELETE '/fx-lock'
s3_record bucket-exists PUT '/fx-lock'
s3_record quota-set PUT '/api/v1/buckets/fx-ver/quota' -H 'content-type: application/json' -d '{"quota":1048576,"size":1048576,"quotatype":"hard"}'
s3_record quota-get GET '/api/v1/buckets/fx-ver/quota'

# HEAD of an object: the headers the console shows
head_record() { # head_record NAME PATH
  local headers
  headers=$(curl -sS -m 30 -I --aws-sigv4 "aws:amz:us-east-1:s3" -u "$ROOT" "$ENDPOINT$2" | tr -d '' | grep -i '^\(content-type\|content-length\|etag\|x-amz-meta-\|x-amz-tagging-count\|x-amz-storage-class\|x-amz-version-id\|cache-control\|content-disposition\|x-amz-object-lock\)' | json_text)
  printf '{"headers":"%s"}
' "$headers" > "$S3OUT/$1.json"
  echo "s3/$1: ok"
}
call "$ROOT" PUT /fx-ver/meta.txt -H 'x-amz-meta-color: red' -H 'content-type: text/plain' -H 'x-amz-tagging: a=b' -d 'meta' >/dev/null
head_record head-object /fx-ver/meta.txt
