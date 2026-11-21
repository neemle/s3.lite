#!/usr/bin/env bash
# Records golden fixtures of the bucket administration calls from a LIVE server with `curl --aws-sigv4` (no mc).
#
#   S3LITE_DEV_KMS_KEY=test-key:MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY= scripts/console_classic_dev.sh start   (a server with a KMS)
#   S3LITE_ENDPOINT=http://localhost:9000 S3LITE_ROOT_USER=admin S3LITE_ROOT_PASSWORD=... frontend-classic/scripts/record-bucket-fixtures.sh
#
# Creates the buckets fx-admin and fx-tagged on the throw-away server and writes src/app/adapter/fixtures/bucket/*.json:
# {"status":..,"body":"<what the server answered>"} per call. Reviewed and committed; a test run never regenerates them.
# The server must have a KMS (encryption is refused without one). Not idempotent: use a fresh server.
set -euo pipefail
cd "$(dirname "$0")/.."
ENDPOINT="${S3LITE_ENDPOINT:-http://localhost:9000}"
ROOT="${S3LITE_ROOT_USER:-admin}:${S3LITE_ROOT_PASSWORD:?set S3LITE_ROOT_PASSWORD}"
OUT=src/app/adapter/fixtures/bucket
mkdir -p "$OUT"

call() { # call METHOD PATH [curl args...]
  local method="$1" path="$2"; shift 2
  curl -sS -m 30 --aws-sigv4 "aws:amz:us-east-1:s3" -u "$ROOT" -X "$method" "$@" "$ENDPOINT$path"
}
sha256_base64() { printf '%s' "$1" | openssl dgst -sha256 -binary | base64; }
json_text() { sed -e 's/\\/\\\\/g' -e 's/"/\\"/g' | tr -d '\r' | awk 'BEGIN{ORS=""} NR>1{print "\\n"} {print}'; }
record() { # record NAME METHOD PATH [curl args...]: the status and the body of one call, as JSON
  local name="$1" method="$2" path="$3"; shift 3
  local reply status body
  reply=$(call "$method" "$path" -w ' [%{http_code}]' "$@" || true)
  status="${reply##* \[}"; status="${status%\]}"; body="${reply% \[*}"
  printf '{"status":%s,"body":"%s"}\n' "$status" "$(printf '%s' "$body" | json_text)" > "$OUT/$name.json"
  echo "bucket/$name: $status"
}
record_xml() { # record_xml NAME METHOD PATH XML: a call with an XML body and the checksum header the server wants
  local name="$1" method="$2" path="$3" xml="$4"
  record "$name" "$method" "$path" -H 'content-type: application/xml' -H "x-amz-checksum-sha256: $(sha256_base64 "$xml")" -H 'x-amz-sdk-checksum-algorithm: SHA256' -d "$xml"
}
put_policy() { call PUT "/fx-admin?policy" -H 'content-type: application/json' -d "$1" >/dev/null; }
NS='xmlns="http://s3.amazonaws.com/doc/2006-03-01/"'
ARN='arn:aws:s3:::fx-admin'
ANON='"Effect":"Allow","Principal":{"AWS":["*"]}'

call PUT /fx-admin >/dev/null
call PUT /fx-tagged >/dev/null

# Anonymous access: the policies the console writes (and one `mc anonymous` wrote), as the server stores them.
record policy-private GET '/fx-admin?policy'
put_policy "{\"Version\":\"2012-10-17\",\"Statement\":[{$ANON,\"Action\":[\"s3:GetBucketLocation\"],\"Resource\":[\"$ARN\"]},{$ANON,\"Action\":[\"s3:ListBucket\"],\"Resource\":[\"$ARN\"]},{$ANON,\"Action\":[\"s3:GetObject\"],\"Resource\":[\"$ARN/*\"]}]}"
record policy-public GET '/fx-admin?policy'
put_policy "{\"Version\":\"2012-10-17\",\"Statement\":[{$ANON,\"Action\":[\"s3:GetBucketLocation\"],\"Resource\":[\"$ARN\"]},{$ANON,\"Action\":[\"s3:ListBucketMultipartUploads\"],\"Resource\":[\"$ARN\"]},{$ANON,\"Action\":[\"s3:ListBucket\"],\"Resource\":[\"$ARN\"],\"Condition\":{\"StringLike\":{\"s3:prefix\":[\"pub/*\"]}}},{$ANON,\"Action\":[\"s3:GetObject\"],\"Resource\":[\"$ARN/pub/*\"]},{$ANON,\"Action\":[\"s3:AbortMultipartUpload\",\"s3:DeleteObject\",\"s3:ListMultipartUploadParts\",\"s3:PutObject\"],\"Resource\":[\"$ARN/up/*\"]}]}"
record policy-rules GET '/fx-admin?policy'
put_policy "{\"Version\":\"2012-10-17\",\"Statement\":[{$ANON,\"Action\":[\"s3:GetBucketLocation\"],\"Resource\":[\"$ARN\"]},{$ANON,\"Action\":[\"s3:ListBucket\"],\"Resource\":[\"$ARN\"],\"Condition\":{\"StringEquals\":{\"s3:prefix\":[\"docs\"]}}},{$ANON,\"Action\":[\"s3:GetObject\"],\"Resource\":[\"$ARN/docs*\"]}]}"
record policy-mc-prefix GET '/fx-admin?policy'
put_policy "{\"Version\":\"2012-10-17\",\"Statement\":[{\"Effect\":\"Deny\",\"Principal\":{\"AWS\":[\"*\"]},\"Action\":[\"s3:DeleteObject\"],\"Resource\":[\"$ARN/keep/*\"]},{$ANON,\"Action\":[\"s3:GetObject\"],\"Resource\":[\"$ARN/*\"]}]}"
record policy-custom GET '/fx-admin?policy'
record policy-delete DELETE '/fx-admin?policy'
record policy-delete-again DELETE '/fx-admin?policy'
record policy-bad-json PUT '/fx-admin?policy' -H 'content-type: application/json' -d 'not json'

# Encryption (needs the KMS of the server)
record encryption-none GET '/fx-admin?encryption'
record_xml encryption-aes256-put PUT '/fx-admin?encryption' "<ServerSideEncryptionConfiguration $NS><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>AES256</SSEAlgorithm></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>"
record encryption-aes256 GET '/fx-admin?encryption'
record_xml encryption-kms-put PUT '/fx-admin?encryption' "<ServerSideEncryptionConfiguration $NS><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>aws:kms</SSEAlgorithm><KMSMasterKeyID>test-key</KMSMasterKeyID></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>"
record encryption-kms GET '/fx-admin?encryption'
record_xml encryption-unknown-key PUT '/fx-admin?encryption' "<ServerSideEncryptionConfiguration $NS><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>aws:kms</SSEAlgorithm><KMSMasterKeyID>no-such-key</KMSMasterKeyID></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>"
record encryption-delete DELETE '/fx-admin?encryption'

# Tags of a bucket, and how the account lists them
record tagging-none GET '/fx-tagged?tagging'
record_xml tagging-put PUT '/fx-tagged?tagging' "<Tagging $NS><TagSet><Tag><Key>env</Key><Value>prod</Value></Tag></TagSet></Tagging>"
record tagging-one GET '/fx-tagged?tagging'
python3 - "$OUT" <<'PY' "$(call GET /api/v1/account)"
import json, sys
out = sys.argv[1]
account = json.loads(sys.argv[2])
entry = [b for b in account["Buckets"] if b["name"] == "fx-tagged"][0]
open(out + "/account-bucket-one-tag.json", "w", encoding="utf8", newline="\n").write(json.dumps({"status": 200, "body": json.dumps(entry)}) + "\n")
PY
record_xml tagging-two-put PUT '/fx-tagged?tagging' "<Tagging $NS><TagSet><Tag><Key>env</Key><Value>prod</Value></Tag><Tag><Key>a key</Key><Value>a value</Value></Tag></TagSet></Tagging>"
python3 - "$OUT" <<'PY' "$(call GET /api/v1/account)"
import json, sys
out = sys.argv[1]
account = json.loads(sys.argv[2])
entry = [b for b in account["Buckets"] if b["name"] == "fx-tagged"][0]
open(out + "/account-bucket-two-tags.json", "w", encoding="utf8", newline="\n").write(json.dumps({"status": 200, "body": json.dumps(entry)}) + "\n")
PY
record tagging-delete DELETE '/fx-tagged?tagging'

# Quota
record quota-none GET '/api/v1/buckets/fx-admin/quota'
record quota-put PUT '/api/v1/buckets/fx-admin/quota' -H 'content-type: application/json' -d '{"quota":5242880,"size":5242880,"quotatype":"hard"}'
record quota-five-mib GET '/api/v1/buckets/fx-admin/quota'
record quota-remove PUT '/api/v1/buckets/fx-admin/quota' -H 'content-type: application/json' -d '{"quota":0,"size":0,"quotatype":"hard"}'

# Versioning on a bucket that was versioned and then suspended
record_xml versioning-suspend PUT '/fx-admin?versioning' "<VersioningConfiguration $NS><Status>Suspended</Status></VersioningConfiguration>"
record versioning-suspended GET '/fx-admin?versioning'
