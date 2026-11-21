#!/usr/bin/env bash
# Records golden fixtures of the identity calls (users, groups, policies, policy mappings, service accounts) from a LIVE server with
# `curl --aws-sigv4` (no mc).
#
#   S3LITE_ENDPOINT=http://localhost:9000 S3LITE_ROOT_USER=admin S3LITE_ROOT_PASSWORD=... frontend-classic/scripts/record-identity-fixtures.sh
#
# Run it on a fresh throw-away server (scripts/console_classic_dev.sh start): it creates the users alice, bob and carol, the groups devs, staff,
# ops (disabled) and idle, the policy fx-photos and a few access keys, and writes src/app/adapter/fixtures/identity/*.json:
# {"status":..,"body":"<what the server answered>"} per call. Reviewed and committed; a test run never regenerates them.
set -euo pipefail
cd "$(dirname "$0")/.."
ENDPOINT="${S3LITE_ENDPOINT:-http://localhost:9000}"
ROOT="${S3LITE_ROOT_USER:-admin}:${S3LITE_ROOT_PASSWORD:?set S3LITE_ROOT_PASSWORD}"
OUT=src/app/adapter/fixtures/identity
mkdir -p "$OUT"
JSON='content-type: application/json'

call() { # call KEY:SECRET METHOD PATH [curl args...]
  local credentials="$1" method="$2" path="$3"; shift 3
  curl -sS -m 30 --aws-sigv4 "aws:amz:us-east-1:s3" -u "$credentials" -X "$method" "$@" "$ENDPOINT$path"
}
json_text() { sed -e 's/\\/\\\\/g' -e 's/"/\\"/g' | tr -d '\r' | awk 'BEGIN{ORS=""} NR>1{print "\\n"} {print}'; }
record() { # record NAME KEY:SECRET METHOD PATH [curl args...]: the status and the body of one call, as JSON
  local name="$1" credentials="$2" method="$3" path="$4"; shift 4
  local reply status body
  reply=$(call "$credentials" "$method" "$path" -w ' [%{http_code}]' "$@" || true)
  status="${reply##* \[}"; status="${status%\]}"; body="${reply% \[*}"
  printf '{"status":%s,"body":"%s"}\n' "$status" "$(printf '%s' "$body" | json_text)" > "$OUT/$name.json"
  echo "identity/$name: $status"
}
quiet() { call "$@" >/dev/null; }

POLICY='{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject","s3:ListBucket"],"Resource":["arn:aws:s3:::photos","arn:aws:s3:::photos/*"]}]}'
quiet "$ROOT" PUT /photos
quiet "$ROOT" PUT /api/v1/users/alice -H "$JSON" -d '{"secretKey":"alicesecret123","status":"enabled"}'
quiet "$ROOT" PUT /api/v1/users/bob -H "$JSON" -d '{"secretKey":"bobsecret12345","status":"enabled"}'
quiet "$ROOT" PUT /api/v1/users/carol -H "$JSON" -d '{"secretKey":"carolsecret123","status":"disabled"}'
quiet "$ROOT" PUT /api/v1/policies/fx-photos -H "$JSON" -d "$POLICY"
quiet "$ROOT" PUT /api/v1/groups/devs/members -H "$JSON" -d '{"members":["alice","bob"],"isRemove":false}'
quiet "$ROOT" PUT /api/v1/groups/ops/members -H "$JSON" -d '{"members":["bob"],"isRemove":false}'
quiet "$ROOT" PUT /api/v1/groups/staff/members -H "$JSON" -d '{"members":["alice"],"isRemove":false}'
quiet "$ROOT" PUT /api/v1/groups/idle/members -H "$JSON" -d '{"members":[],"isRemove":false}'
quiet "$ROOT" PUT /api/v1/policy-mappings -G --data-urlencode 'policyName=readwrite,fx-photos' --data-urlencode 'userOrGroup=alice' --data-urlencode 'isGroup=false'
quiet "$ROOT" PUT /api/v1/policy-mappings -G --data-urlencode 'policyName=readonly' --data-urlencode 'userOrGroup=devs' --data-urlencode 'isGroup=true'
quiet "$ROOT" PUT '/api/v1/groups/ops/status?status=disabled'
EXPIRES=$(date -u -d '+30 days' +%Y-%m-%dT%H:%M:%SZ)
record sa-create-custom "$ROOT" PUT /api/v1/service-accounts -H "$JSON" -d "{\"targetUser\":\"alice\",\"accessKey\":\"fxkeyalice0001\",\"secretKey\":\"fxsecretalice00001\",\"name\":\"backup\",\"description\":\"nightly backup\",\"expiration\":\"$EXPIRES\",\"policy\":$POLICY}"
record sa-create-generated "$ROOT" PUT /api/v1/service-accounts -H "$JSON" -d '{"name":"generated"}'
record sa-create-unknown-user "$ROOT" PUT /api/v1/service-accounts -H "$JSON" -d '{"targetUser":"nobody","name":"x"}'
record sa-create-bad-expiry "$ROOT" PUT /api/v1/service-accounts -H "$JSON" -d '{"targetUser":"alice","name":"far","expiration":"2099-01-01T00:00:00Z"}'
record sa-create-by-user alice:alicesecret123 PUT /api/v1/service-accounts -H "$JSON" -d '{"accessKey":"fxkeyalice0002","secretKey":"fxsecretalice00002"}'

record users "$ROOT" GET /api/v1/users
record users-with-bucket "$ROOT" GET '/api/v1/users?bucket=photos'
record user-alice "$ROOT" GET /api/v1/users/alice
record user-bob "$ROOT" GET /api/v1/users/bob
record user-carol "$ROOT" GET /api/v1/users/carol
record user-missing "$ROOT" GET /api/v1/users/nobody
record user-self-service alice:alicesecret123 GET /api/v1/users/alice
record user-denied bob:bobsecret12345 GET /api/v1/users/alice
record groups "$ROOT" GET /api/v1/groups
record group-devs "$ROOT" GET /api/v1/groups/devs
record group-ops "$ROOT" GET /api/v1/groups/ops
record group-idle "$ROOT" GET /api/v1/groups/idle
record group-missing "$ROOT" GET /api/v1/groups/nothing
record group-remove-not-empty "$ROOT" PUT /api/v1/groups/devs/members -H "$JSON" -d '{"members":[],"isRemove":true}'
record policies "$ROOT" GET /api/v1/policies
record policies-with-bucket "$ROOT" GET '/api/v1/policies?bucket=photos'
record policy-readonly "$ROOT" GET /api/v1/policies/readonly
record policy-photos "$ROOT" GET /api/v1/policies/fx-photos
record policy-missing "$ROOT" GET /api/v1/policies/nothing
record policy-bad-json "$ROOT" PUT /api/v1/policies/broken -H "$JSON" -d 'not json'
record policy-remove-builtin "$ROOT" DELETE /api/v1/policies/readwrite
record entities-policy "$ROOT" GET /api/v1/policy-mappings -G --data-urlencode 'policy=readonly'
record entities-policy-user "$ROOT" GET /api/v1/policy-mappings -G --data-urlencode 'policy=fx-photos'
record entities-user "$ROOT" GET /api/v1/policy-mappings -G --data-urlencode 'user=alice'
record entities-none "$ROOT" GET /api/v1/policy-mappings -G --data-urlencode 'policy=writeonly'
record sa-list-alice "$ROOT" GET '/api/v1/service-accounts?user=alice'
record sa-list-nobody "$ROOT" GET '/api/v1/service-accounts?user=carol'
record sa-info "$ROOT" GET /api/v1/service-accounts/fxkeyalice0001
record sa-info-implied "$ROOT" GET /api/v1/service-accounts/fxkeyalice0002
record sa-info-missing "$ROOT" GET /api/v1/service-accounts/nothing
record user-set-status-bad "$ROOT" PUT '/api/v1/users/bob/status?status=bogus'
record user-secret-short "$ROOT" PUT /api/v1/users/bob -H "$JSON" -d '{"secretKey":"short","status":"enabled"}'
record user-root-secret "$ROOT" PUT /api/v1/users/admin -H "$JSON" -d '{"secretKey":"anothersecret12","status":"enabled"}'
