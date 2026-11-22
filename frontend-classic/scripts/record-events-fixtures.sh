#!/usr/bin/env bash
# Records golden fixtures of the bucket events and replication calls from LIVE servers with `curl --aws-sigv4` (no mc).
#
# Needs two throw-away servers: A (the source, with a webhook target `notify_webhook:1` that is running: set it with
# PUT /api/v1/config/kv and restart once) and B (the destination), and the names under which A reaches them:
#   S3LITE_ENDPOINT=http://localhost:9000 S3LITE_ENDPOINT_B=http://localhost:9001 \
#   S3LITE_TARGET_HOST=consoleevt-b:9000 S3LITE_LOOP_HOST=consoleevt-a:9000 S3LITE_ROOT_PASSWORD=... \
#   frontend-classic/scripts/record-events-fixtures.sh
#
# Writes src/app/adapter/fixtures/events/*.json and fixtures/replication/*.json: {"status":..,"body":"<what the server answered>"}
# per call. Reviewed and committed; a test run never regenerates them. Creates the buckets fx-events, fx-src, fx-dst, fx-loop-dst:
# not idempotent, use fresh servers.
set -euo pipefail
cd "$(dirname "$0")/.."
ENDPOINT="${S3LITE_ENDPOINT:-http://localhost:9000}"
ENDPOINT_B="${S3LITE_ENDPOINT_B:-http://localhost:9001}"
TARGET_HOST="${S3LITE_TARGET_HOST:-consoleevt-b:9000}"
LOOP_HOST="${S3LITE_LOOP_HOST:-consoleevt-a:9000}"
ROOT="${S3LITE_ROOT_USER:-admin}:${S3LITE_ROOT_PASSWORD:?set S3LITE_ROOT_PASSWORD}"
EVENTS=src/app/adapter/fixtures/events
REPLICATION=src/app/adapter/fixtures/replication
mkdir -p "$EVENTS" "$REPLICATION"
NS='xmlns="http://s3.amazonaws.com/doc/2006-03-01/"'

call() { # call BASE METHOD PATH [curl args...]
  local base="$1" method="$2" path="$3"; shift 3
  curl -sS -m 30 --aws-sigv4 "aws:amz:us-east-1:s3" -u "$ROOT" -X "$method" "$@" "$base$path"
}
sha256_base64() { printf '%s' "$1" | openssl dgst -sha256 -binary | base64; }
json_text() { sed -e 's/\\/\\\\/g' -e 's/"/\\"/g' | tr -d '\r' | awk 'BEGIN{ORS=""} NR>1{print "\\n"} {print}'; }
record() { # record DIR NAME BASE METHOD PATH [curl args...]: the status and the body of one call, as JSON
  local dir="$1" name="$2" base="$3" method="$4" path="$5"; shift 5
  local reply status body
  reply=$(call "$base" "$method" "$path" -w ' [%{http_code}]' "$@" || true)
  status="${reply##* \[}"; status="${status%\]}"; body="${reply% \[*}"
  printf '{"status":%s,"body":"%s"}\n' "$status" "$(printf '%s' "$body" | json_text)" > "$dir/$name.json"
  echo "$(basename "$dir")/$name: $status"
}
record_xml() { # record_xml DIR NAME BASE METHOD PATH XML: a call with an XML body and the checksum header the server wants
  local dir="$1" name="$2" base="$3" method="$4" path="$5" xml="$6"
  record "$dir" "$name" "$base" "$method" "$path" -H 'content-type: application/xml' -H "x-amz-checksum-sha256: $(sha256_base64 "$xml")" -H 'x-amz-sdk-checksum-algorithm: SHA256' -d "$xml"
}
make_versioned() { # make_versioned BASE BUCKET
  call "$1" PUT "/$2" >/dev/null
  local xml="<VersioningConfiguration $NS><Status>Enabled</Status></VersioningConfiguration>"
  call "$1" PUT "/$2?versioning" -H 'content-type: application/xml' -H "x-amz-checksum-sha256: $(sha256_base64 "$xml")" -H 'x-amz-sdk-checksum-algorithm: SHA256' -d "$xml" >/dev/null
}
queue() { # queue ARN EVENT... (prefix and suffix come from PREFIX and SUFFIX): one QueueConfiguration
  local arn="$1"; shift
  local events="" filter="" event
  for event in "$@"; do events="$events<Event>$event</Event>"; done
  [ -n "${PREFIX:-}" ] && filter="$filter<FilterRule><Name>prefix</Name><Value>$PREFIX</Value></FilterRule>"
  [ -n "${SUFFIX:-}" ] && filter="$filter<FilterRule><Name>suffix</Name><Value>$SUFFIX</Value></FilterRule>"
  [ -n "$filter" ] && filter="<Filter><S3Key>$filter</S3Key></Filter>"
  printf '<QueueConfiguration>%s<Queue>%s</Queue>%s%s</QueueConfiguration>' "${ID:+<Id>$ID</Id>}" "$arn" "$events" "$filter"
}

# Events -----------------------------------------------------------------------------------------------------------------
call "$ENDPOINT" PUT /fx-events >/dev/null
ARN=arn:minio:sqs::1:webhook
record "$EVENTS" info-with-webhook "$ENDPOINT" GET /api/v1/info
record "$EVENTS" notification-empty "$ENDPOINT" GET '/fx-events?notification'
one=$(PREFIX=img/ SUFFIX=.png queue "$ARN" s3:ObjectCreated:\* s3:ObjectRemoved:\*)
record_xml "$EVENTS" notification-put "$ENDPOINT" PUT '/fx-events?notification' "<NotificationConfiguration $NS>$one</NotificationConfiguration>"
record "$EVENTS" notification-one "$ENDPOINT" GET '/fx-events?notification'
plain=$(ID=plain queue "$ARN" s3:ObjectAccessed:\*)
many=$(queue "$ARN" s3:Scanner:ManyVersions s3:Scanner:LargeVersions s3:Scanner:BigPrefix s3:ObjectTransition:\* s3:Replication:\* s3:BucketCreated:\*)
record_xml "$EVENTS" notification-put-two "$ENDPOINT" PUT '/fx-events?notification' "<NotificationConfiguration $NS>$plain$many</NotificationConfiguration>"
record "$EVENTS" notification-two "$ENDPOINT" GET '/fx-events?notification'
record_xml "$EVENTS" notification-unknown-arn "$ENDPOINT" PUT '/fx-events?notification' "<NotificationConfiguration $NS>$(queue arn:minio:sqs::9:webhook s3:ObjectCreated:\*)</NotificationConfiguration>"
record_xml "$EVENTS" notification-clear "$ENDPOINT" PUT '/fx-events?notification' "<NotificationConfiguration $NS></NotificationConfiguration>"
record "$EVENTS" config-set "$ENDPOINT" PUT /api/v1/config/kv -H 'content-type: text/plain' -d 'notify_webhook:fx-second endpoint=http://consoleevt-recv:8080/second comment="a note with blanks"'
record "$EVENTS" config-reset "$ENDPOINT" DELETE /api/v1/config/kv -H 'content-type: text/plain' -d 'notify_webhook:fx-second'
record "$EVENTS" config-reset-missing "$ENDPOINT" DELETE /api/v1/config/kv -H 'content-type: text/plain' -d 'notify_webhook:fx-missing'
record "$EVENTS" config-set-unknown "$ENDPOINT" PUT /api/v1/config/kv -H 'content-type: text/plain' -d 'notify_webhook:fx-bad nosuchkey=1'

# Replication: A -> B, and A -> A (a second target needs another endpoint) ----------------------------------------------------
make_versioned "$ENDPOINT" fx-src
make_versioned "$ENDPOINT_B" fx-dst
make_versioned "$ENDPOINT" fx-loop-dst
make_versioned "$ENDPOINT_B" fx-dst-other
target() { # target ENDPOINT-HOST BUCKET
  printf '{"sourcebucket":"fx-src","endpoint":"%s","credentials":{"accessKey":"%s","secretKey":"%s"},"targetbucket":"%s","secure":false,"type":"replication","region":"us-east-1","replicationSync":false,"healthCheckDuration":30000000000}' "$1" "${ROOT%%:*}" "${ROOT#*:}" "$2"
}
record "$REPLICATION" replication-none "$ENDPOINT" GET '/fx-src?replication'
record "$REPLICATION" targets-none "$ENDPOINT" GET /api/v1/buckets/fx-src/replication-targets
record "$REPLICATION" target-put "$ENDPOINT" PUT /api/v1/buckets/fx-src/replication-targets -d "$(target "$TARGET_HOST" fx-dst)"
record "$REPLICATION" target-put-same "$ENDPOINT" PUT /api/v1/buckets/fx-src/replication-targets -d "$(target "$TARGET_HOST" fx-dst)"
record "$REPLICATION" target-put-other-bucket "$ENDPOINT" PUT /api/v1/buckets/fx-src/replication-targets -d "$(target "$TARGET_HOST" fx-dst-other)"
record "$REPLICATION" target-put-loop "$ENDPOINT" PUT /api/v1/buckets/fx-src/replication-targets -d "$(target "$LOOP_HOST" fx-loop-dst)"
record "$REPLICATION" targets-list "$ENDPOINT" GET /api/v1/buckets/fx-src/replication-targets
arn_of() { call "$ENDPOINT" GET /api/v1/buckets/fx-src/replication-targets | python3 -c "import sys,json; print([t['arn'] for t in json.load(sys.stdin) if t['targetbucket']=='$1'][0])"; }
ARN_DST=$(arn_of fx-dst)
ARN_LOOP=$(arn_of fx-loop-dst)
rule() { # rule ID PRIORITY ARN FILTER-XML (the rest are the defaults the console sets)
  printf '<Rule><ID>%s</ID><Status>Enabled</Status><Priority>%s</Priority><DeleteMarkerReplication><Status>Enabled</Status></DeleteMarkerReplication><DeleteReplication><Status>Disabled</Status></DeleteReplication><Destination><Bucket>%s</Bucket></Destination><SourceSelectionCriteria><ReplicaModifications><Status>Enabled</Status></ReplicaModifications></SourceSelectionCriteria>%s<ExistingObjectReplication><Status>Disabled</Status></ExistingObjectReplication></Rule>' "$1" "$2" "$3" "$4"
}
record_xml "$REPLICATION" replication-put-no-role "$ENDPOINT" PUT '/fx-src?replication' "<ReplicationConfiguration $NS>$(rule all 1 "$ARN_DST" '<Filter><Prefix></Prefix></Filter>')</ReplicationConfiguration>"
record_xml "$REPLICATION" replication-put "$ENDPOINT" PUT '/fx-src?replication' "<ReplicationConfiguration $NS><Role></Role>$(rule all 1 "$ARN_DST" '<Filter><Prefix></Prefix></Filter>')</ReplicationConfiguration>"
record "$REPLICATION" replication-one "$ENDPOINT" GET '/fx-src?replication'
filtered=$(rule docs 5 "$ARN_DST" '<Filter><And><Prefix>docs/</Prefix><Tag><Key>team</Key><Value>blue</Value></Tag><Tag><Key>tier</Key><Value>gold</Value></Tag></And></Filter>')
# The server refuses delete markers together with a single tag filter (an And filter passes).
tagged=$(rule tagged 7 "$ARN_LOOP" '<Filter><Tag><Key>team</Key><Value>red</Value></Tag></Filter>' | sed 's#<DeleteMarkerReplication><Status>Enabled#<DeleteMarkerReplication><Status>Disabled#')
record_xml "$REPLICATION" replication-put-tag-and-delete-markers "$ENDPOINT" PUT '/fx-src?replication' "<ReplicationConfiguration $NS><Role></Role>$(rule tagged 7 "$ARN_LOOP" '<Filter><Tag><Key>team</Key><Value>red</Value></Tag></Filter>')</ReplicationConfiguration>"
record_xml "$REPLICATION" replication-put-two "$ENDPOINT" PUT '/fx-src?replication' "<ReplicationConfiguration $NS><Role></Role>$filtered$tagged</ReplicationConfiguration>"
record "$REPLICATION" replication-two "$ENDPOINT" GET '/fx-src?replication'
record "$REPLICATION" target-remove "$ENDPOINT" DELETE "/api/v1/buckets/fx-src/replication-targets?arn=$ARN_LOOP"
record_xml "$REPLICATION" replication-put-after-remove "$ENDPOINT" PUT '/fx-src?replication' "<ReplicationConfiguration $NS><Role></Role>$filtered</ReplicationConfiguration>"
record "$REPLICATION" targets-after-remove "$ENDPOINT" GET /api/v1/buckets/fx-src/replication-targets
record "$REPLICATION" replication-delete "$ENDPOINT" DELETE '/fx-src?replication'
record "$REPLICATION" replication-after-delete "$ENDPOINT" GET '/fx-src?replication'
record "$REPLICATION" targets-after-delete "$ENDPOINT" GET /api/v1/buckets/fx-src/replication-targets
record "$REPLICATION" target-remove-missing "$ENDPOINT" DELETE "/api/v1/buckets/fx-src/replication-targets?arn=$ARN_DST"
