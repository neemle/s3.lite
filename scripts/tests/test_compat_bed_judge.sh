#!/usr/bin/env bash
# The judgements of the compatibility bed (scripts/compat_bed/judge.sh, bed.jq): only the listed differences pass, only
# for the reader and the look they are listed for; what two writers must have in common; the drive helpers.
. "$(dirname "$0")/lib.sh"
JUDGE=$SCRIPTS/compat_bed/judge.sh
DRIVES=$SCRIPTS/compat_bed/drives.sh

# unexpected <reader> <look name> <array of [path, older, newer]>: how many of the differences nothing accepts
unexpected() {
  jq -n -L "$SCRIPTS/compat_bed" --arg reader "$1" --arg seen "$2" --argjson d "$3" \
    'include "bed"; $d | unexpected($reader; $seen) | length'
}
# unexplained <array of [path, original, ours]>
unexplained() { jq -n -L "$SCRIPTS/compat_bed" --argjson d "$1" 'include "bed"; $d | unexplained | length'; }

DOOMED='[["/admin/user/doomed-b","not found","disabled"],["/admin/users/SVCDOOMEDA001","<absent>",null]]'
CORS='[["/buckets/cfg/settings/cors/CORSRules",[1],"<absent>"],["/buckets/cfg/settings/cors/error","<absent>","404"]]'

test_a_listed_difference_is_accepted_for_its_reader_and_its_look() {
  eq "tombstones at hand-back" 0 "$(unexpected original 4-handback "$DOOMED")"
  eq "tombstones at the last look" 0 "$(unexpected original 5-again "$DOOMED")"
  eq "no CORS document at take-over" 0 "$(unexpected original 2-takeover "$CORS")"
}

test_the_same_difference_elsewhere_fails_the_bed() {
  local one='[["/admin/user/doomed-b","not found","disabled"]]' path
  eq "this server reading" 1 "$(unexpected ours 4-handback "$one")"
  eq "another look" 1 "$(unexpected original 3-continue "$one")"
  eq "the control run" 1 "$(unexpected original 1-control "$one")"
  for path in /admin/user/doomed-b/extra /admin/user/doomed-c /buckets/other/settings/cors/CORSRules \
    /buckets/plain/versions/k/body; do
    eq "$path at hand-back" 1 "$(unexpected original 4-handback "[[\"$path\",1,2]]")"
    eq "$path at take-over" 1 "$(unexpected original 2-takeover "[[\"$path\",1,2]]")"
  done
}

test_the_values_must_be_the_expected_ones() {
  local path=/buckets/cfg/settings/cors/error after
  eq "the 404 of the original" 0 \
    "$(unexpected original 2-takeover "[[\"$path\",\"<absent>\",\"NoSuchCORSConfiguration/404\"]]")"
  for after in '"500"' '"InternalError/500"' '"<absent>"' null; do
    eq "a server error: $after" 1 "$(unexpected original 2-takeover "[[\"$path\",\"<absent>\",$after]]")"
  done
  path=/buckets/cfg/settings/cors/CORSRules
  eq "rules gone" 0 "$(unexpected original 2-takeover "[[\"$path\",[{\"AllowedMethods\":[\"GET\"]}],\"<absent>\"]]")"
  eq "no rules before" 1 "$(unexpected original 2-takeover "[[\"$path\",\"<absent>\",\"<absent>\"]]")"
  eq "other rules" 1 "$(unexpected original 2-takeover "[[\"$path\",[1],[2]]]")"
}

test_a_tombstone_read_must_look_like_one() {
  local svc='"error: Unable to get information of the service account: Access Denied. (Authentication failed)"'
  local good="[[\"/admin/svc/SVCDOOMEDA001\",\"not found\",$svc],
    [\"/admin/user/doomed-a\",\"not found\",[\"disabled\",[]]],[\"/admin/users/doomed-a\",\"<absent>\",null]]"
  eq "the known tombstones" 0 "$(unexpected original 5-again "$good")"
  eq "the looks in the other order" 0 "$(unexpected original 5-again "$(jq -cn --argjson g "$good" '$g | map([.[0], .[2], .[1]])')")"
  eq "anything else" 4 "$(unexpected original 5-again '[["/admin/svc/SVCDOOMEDA001","not found","error: internal error"],
    ["/admin/user/doomed-a","not found","internal error"],["/admin/user/doomed-a","enabled",["disabled",[]]],
    ["/admin/users/doomed-a","<absent>","x"]]')"
  eq "the CORS look is not symmetric" 1 "$(unexpected original 2-takeover \
    '[["/buckets/cfg/settings/cors/error","NoSuchCORSConfiguration/404","<absent>"]]')"
}

# structure_of <file> <MetaSys key>...
structure_of() {
  local file=$1
  shift
  jq -n '{"lock/default/xl.meta": {versions: [{MetaSys: (["x-minio-internal-inline-data"] + $ARGS.positional),
    MetaUsr: ["etag"]}]}}' --args "$@" >"$file"
}

test_structure_differences_need_a_stated_reason() {
  local stamp=x-minio-internal-objectlock-retention-timestamp
  structure_of "$TMP/plain.json"
  structure_of "$TMP/stamp.json" $stamp
  run "$JUDGE" structure "$TMP/plain.json" "$TMP/stamp.json"
  eq "the listed key passes" "0 []" "$CODE $OUT"
  run "$JUDGE" structure "$TMP/stamp.json" "$TMP/plain.json"
  eq "the listed key on the other side fails" 1 "$CODE"
  has "the path, item by item" '/lock/default/xl.meta/versions[0]/MetaSys' "$OUT"
  structure_of "$TMP/other.json" x-minio-internal-other
  run "$JUDGE" structure "$TMP/plain.json" "$TMP/other.json"
  eq "another key in the same place fails" 1 "$CODE"
  structure_of "$TMP/both.json" $stamp x-minio-internal-other
  run "$JUDGE" structure "$TMP/plain.json" "$TMP/both.json"
  eq "the listed key with another fails" 1 "$CODE"
}

test_a_file_only_one_server_writes_fails() {
  echo '{".minio.sys/new/xl.meta": {"a": 1}}' >"$TMP/one.json"
  echo '{}' >"$TMP/none.json"
  run "$JUDGE" structure "$TMP/one.json" "$TMP/none.json"
  eq "the file fails" 1 "$CODE"
  run "$JUDGE" structure "$TMP/one.json" "$TMP/absent.json"
  eq "a missing input is not a pass" 2 "$CODE"
  : >"$TMP/empty.json"
  run "$JUDGE" structure "$TMP/empty.json" "$TMP/empty.json"
  eq "two empty inputs are not a pass" 2 "$CODE"
}

test_cors_keys_are_accepted_only_on_the_bucket_that_has_cors() {
  local tail=.metadata.bin/xl.meta/record/msgpack/CorsConfigXML
  eq "cfg" 0 "$(unexplained "[[\"/.minio.sys/buckets/cfg/$tail\",\"<absent>\",\"bytes\"]]")"
  eq "plain" 1 "$(unexplained "[[\"/.minio.sys/buckets/plain/$tail\",\"<absent>\",\"bytes\"]]")"
}

test_a_reordered_rest_fails() {
  local order='/.minio.sys/buckets/cfg/.metadata.bin/xl.meta/record/key order'
  eq "the two names added" 0 "$(unexplained "[[\"$order\",[\"a\",\"b\"],[\"a\",\"CorsConfigXML\",\"CorsConfigUpdatedAt\",\"b\"]]]")"
  eq "the rest reordered" 1 "$(unexplained "[[\"$order\",[\"a\",\"b\"],[\"b\",\"CorsConfigXML\",\"CorsConfigUpdatedAt\",\"a\"]]]")"
}

# state <time> <peer key:deployment id:name>...: the record of a site replication state
state() {
  local when=$1
  shift
  jq -cn --arg when "$when" '{srState: {peers: ([$ARGS.positional[] | split(":")
      | {key: .[0], value: {deploymentID: .[1], name: .[2]}}] | from_entries), updatedAt: $when}} | tojson
    | {size: utf8bytelength, "meta keys": [], sealed: false, text: .}' --args "$@" >"$TMP/state.json"
  "$JUDGE" document "$TMP/state.json" '{"1":"<A>","2":"<B>"}'
}

test_the_outline_keeps_the_order_of_names_and_the_order_of_peer_ids() {
  local first
  first=$(state 2026-01-02T03:04:05.5Z 1:1:A 2:2:B)
  eq "another time" "$first" "$(state 2027-09-08T07:06:05Z 1:1:A 2:2:B)"
  eq "compact" true "$(jq -r .compact <<<"$first")"
  eq "other order of ids differs" false "$([ "$first" = "$(state 2026-01-02T03:04:05.5Z 2:2:B 1:1:A)" ] && echo true || echo false)"
  eq "the zero time differs" false "$([ "$first" = "$(state 0001-01-01T00:00:00Z 1:1:A 2:2:B)" ] && echo true || echo false)"
}

test_the_outline_tells_apart_peers_stored_under_the_ids_of_each_other() {
  local right other
  right=$(state x 1:1:siteA 2:2:siteB)
  for other in "1:2:siteA 2:1:siteB" "1:1:siteB 2:2:siteA" "siteA:1:siteA siteB:2:siteB"; do
    # shellcheck disable=SC2086
    eq "$other" false "$([ "$right" = "$(state x $other)" ] && echo true || echo false)"
  done
}

test_a_record_missing_for_a_writer_is_a_failure() {
  local written
  echo '{"original":{"turn":{"size":1}},"ours":{"turn":{"size":1}}}' >"$TMP/written.json"
  run "$JUDGE" writers "$TMP/written.json" turn
  eq "equal records" "0 []" "$CODE $OUT"
  for written in '{"original":{"turn":{"size":1}}}' '{}' '{"original":{"turn":null},"ours":{"turn":null}}' \
    '{"original":{"turn":{"size":1}},"ours":{"turn":{"size":2}}}' \
    '{"original":{"turn":{"error":"x"}},"ours":{"turn":{"error":"x"}}}'; do
    echo "$written" >"$TMP/written.json"
    run "$JUDGE" writers "$TMP/written.json" turn
    eq "$written" 1 "$CODE"
  done
}

test_a_tier_record_has_to_hold_the_account_that_was_set_last() {
  echo '{"size":1,"meta keys":[],"sealed":false,"plain":"x BEDTIERKEYA001 bed-tier-secret-a-001"}' >"$TMP/tier.json"
  run "$JUDGE" tier "$TMP/tier.json" false BEDTIERKEYA001 bed-tier-secret-a-001
  eq "the account set last" "0 []" "$CODE $OUT"
  run "$JUDGE" tier "$TMP/tier.json" false BEDTIERKEYB001 bed-tier-secret-b-001
  eq "another account" "1 2" "$CODE $(jq length <<<"$OUT")"
  run "$JUDGE" tier "$TMP/tier.json" true BEDTIERKEYA001
  eq "not sealed on a deployment with a KMS" 1 "$CODE"
  echo null >"$TMP/tier.json"
  run "$JUDGE" tier "$TMP/tier.json" false BEDTIERKEYA001
  eq "no record" 1 "$CODE"
}

test_the_state_of_a_site_names_both_peers_and_the_edit() {
  local ids='{"siteA":"1","siteB":"2"}' peer='"replicate-ilm-expiry":true'
  echo "{\"srState\":{\"peers\":{\"1\":{\"deploymentID\":\"1\",\"name\":\"siteA\",$peer},
    \"2\":{\"deploymentID\":\"2\",\"name\":\"siteB\",$peer,\"sync\":\"enable\",
    \"defaultbandwidth\":{\"bandwidthLimitPerBucket\":2000000000}}}}}" >"$TMP/site.json"
  run "$JUDGE" site "$TMP/site.json" "$ids" siteA true
  eq "a stored edit" "0 []" "$CODE $OUT"
  run "$JUDGE" site "$TMP/site.json" '{"siteA":"2","siteB":"1"}' siteB false
  eq "the ids swapped" 1 "$CODE"
  sed -i 's/"sync":"enable"/"sync":""/; s/true,"sync"/false,"sync"/' "$TMP/site.json"
  run "$JUDGE" site "$TMP/site.json" "$ids" siteA true
  eq "the edit and the expiry flag gone" "1 2" "$CODE $(jq length <<<"$OUT")"
}

test_planted_records_that_change_are_named() {
  mkdir -p "$TMP/d1" "$TMP/d2"
  "$DRIVES" plant "$TMP/d1" "$TMP/d2"
  run "$DRIVES" damage "$TMP/d1" "$TMP/d2"
  eq "untouched" "0 " "$CODE $OUT"
  printf x >>"$TMP/d2/.minio.sys/bed-feature/records.msgp"
  rm "$TMP/d1/.minio.sys/config/bed-feature/state.json"
  run "$DRIVES" damage "$TMP/d1" "$TMP/d2"
  eq "one removed, one changed" "1 d1/.minio.sys/config/bed-feature/state.json
d2/.minio.sys/bed-feature/records.msgp" "$CODE $OUT"
}

test_changes_leave_out_the_bookkeeping_and_the_random_names() {
  local uuid=01234567-89ab-cdef-0123-456789abcdef
  mkdir -p "$TMP/c/bucket/$uuid" "$TMP/c/.minio.sys/tmp" "$TMP/c/.minio.sys/config"
  echo 1 >"$TMP/c/bucket/$uuid/part.1"
  echo 1 >"$TMP/c/.minio.sys/config/a b"
  echo 1 >"$TMP/c/.minio.sys/tmp/x"
  "$DRIVES" files "$TMP/c" >"$TMP/before"
  has "a path with a space, by drive" 'd1/.minio.sys/config/a b' "$(cat "$TMP/before")"
  rm "$TMP/c/bucket/$uuid/part.1" "$TMP/c/.minio.sys/tmp/x"
  echo 2 >"$TMP/c/.minio.sys/config/a b"
  echo 1 >"$TMP/c/bucket/new"
  "$DRIVES" files "$TMP/c" >"$TMP/after"
  eq "what changed" '{"d1/.minio.sys/config/a b":"rewritten","d1/bucket/<uuid>/part.1":"removed","d1/bucket/new":"added"}' \
    "$("$DRIVES" changes "$TMP/before" "$TMP/after" | jq -cS .)"
}

# the command itself, older against newer: the judgement below it is tested above on prepared differences
test_look_compares_the_older_observation_with_the_newer_one() {
  echo '{"body":"a"}' >"$TMP/older.json"
  echo '{"body":"b"}' >"$TMP/newer.json"
  run "$JUDGE" look ours 2-takeover "$TMP/older.json" "$TMP/older.json"
  eq "the same look" "0 []" "$CODE $OUT"
  run "$JUDGE" look ours 2-takeover "$TMP/older.json" "$TMP/newer.json"
  eq "another body" '1 [["/body","a","b"]]' "$CODE $OUT"
  echo '{"buckets":{"cfg":{"settings":{"cors":{}}}}}' >"$TMP/older.json"
  echo '{"buckets":{"cfg":{"settings":{"cors":{"error":"404"}}}}}' >"$TMP/newer.json"
  run "$JUDGE" look original 2-takeover "$TMP/older.json" "$TMP/newer.json"
  eq "a listed difference, for its reader" "0 []" "$CODE $OUT"
  run "$JUDGE" look ours 2-takeover "$TMP/older.json" "$TMP/newer.json"
  eq "the same for another reader" 1 "$CODE"
  run "$JUDGE" look original 2-takeover "$TMP/older.json" "$TMP/absent.json"
  eq "a missing look is not a pass" 2 "$CODE"
}

test_a_name_that_a_listing_cannot_hold_is_refused() {
  local name number=0
  for name in $'a\tb' $'a\nb' 'a\b' $'a\xffb'; do
    number=$((number + 1))
    mkdir -p "$TMP/name$number/bucket"
    echo 1 >"$TMP/name$number/bucket/$name"
    run "$DRIVES" files "$TMP/name$number"
    eq "$(printf %q "$name")" 2 "$CODE"
  done
  printf 'd1/a\tb\t0123456789abcdef\n' >"$TMP/listing"
  run "$DRIVES" changes "$TMP/listing" "$TMP/listing"
  eq "a line of three fields" 2 "$CODE"
}

test_a_document_that_jq_cannot_keep_is_not_compared() {
  printf '%s\n' '{"size":14,"meta keys":[],"sealed":false,"head":"","text":"{\"x\":\"\\udcff\"}"}' >"$TMP/lone.json"
  run "$JUDGE" document "$TMP/lone.json"
  eq "a lone surrogate" true "$(jq 'has("error")' <<<"$OUT")"
}


test_every_accepted_difference_says_why_and_where() {
  local bed=$SCRIPTS/compat_bed
  eq "structure" true "$(jq -n -L "$bed" 'include "bed"; structure_known
    | length > 0 and all(.[]; (.why | length) > 0 and (.path | length) > 0)')"
  eq "looks" true "$(jq -n -L "$bed" 'include "bed"; look_known | length > 0 and all(.[];
    (.why | length) > 0 and (.path | length) > 0 and (.reader | length) > 0 and (.labels | length) > 0 and (.rule | length) > 0)')"
}
run_tests
