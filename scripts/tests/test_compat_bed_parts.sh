#!/usr/bin/env bash
# The parts of the compatibility bed that need no server: XML answers as JSON, listed names, payloads and their
# checksums, the reading of server logs, and the variants of a request.
. "$(dirname "$0")/lib.sh"
BED=$SCRIPTS/compat_bed
. "$BED/client.sh"
. "$BED/payload.sh"
. "$BED/server.sh"
export PAYLOADS=$TMP

xml() { printf '%s' "$1" | jq -cRs -L "$BED" "include \"xml\"; ${2:-xml}"; }

test_an_xml_answer_is_read_as_json() {
  eq "names and lists" '{"IsTruncated":"false","Contents":[{"Key":"a & <b>"},{"Key":"c>d"}]}' \
    "$(xml '<?xml version="1.0" encoding="UTF-8"?>
<ListBucketResult xmlns="x"><IsTruncated>false</IsTruncated><Contents><Key>a &amp; &lt;b&gt;</Key></Contents>
<Contents><Key>c>d</Key></Contents></ListBucketResult>')"
  eq "an empty root" '""' "$(xml '<LocationConstraint xmlns="x"/>')"
  eq "an empty root, closed" '""' "$(xml '<VersioningConfiguration></VersioningConfiguration>')"
  eq "one or more read alike" '["a"]' "$(xml '<R><C>a</C></R>' 'xml | [.C | list[]]')"
  local broken
  for broken in '' 'no document' '<a><b></a>' '<a>' '<a/><b/>'; do
    run xml "$broken"
    CHECKS=$((CHECKS + 1))
    [ "$CODE" != 0 ] || fail "read as a document: '$broken' as $OUT"
  done
}

test_a_listed_name_is_decoded() {
  eq "spaces, signs and UTF-8" '"sp ace+pct% ünï/文"' \
    "$(printf '%s' 'sp+ace%2Bpct%25+%C3%BCn%C3%AF/%E6%96%87' | jq -cRs -L "$BED" 'include "xml"; urldecode')"
}

test_a_payload_is_the_same_every_time() {
  local a b
  a=$(noise 100000 7)
  eq "size" 100000 "$(wc -c <"$a")"
  eq "zeros after 70000 bytes" 30000 "$(tail -c 30000 "$a" | tr -d '\0' | wc -c | awk '{ print 30000 - $1 }')"
  b=$(sha256sum <"$a")
  rm "$a"
  eq "again" "$b" "$(sha256sum <"$(noise 100000 7)")"
  CHECKS=$((CHECKS + 1))
  [ "$(sha256sum <"$(noise 1000 1)")" != "$(sha256sum <"$(noise 1000 2)")" ] || fail "two seeds give the same bytes"
  CHECKS=$((CHECKS + 1))
  [ "$(head -c 70000 "$a" | gzip -c | wc -c)" -gt 68000 ] || fail "the first bytes compress"
  eq "empty" 0 "$(wc -c <"$(noise 0 1)")"
  eq "text size" 200 "$(wc -c <"$(text 200 3)")"
  eq "text lines differ" "00000000 seed 3 the quick brown fox jumps over the lazy dog
00000001 seed 3 the quick brown fox jumps over the lazy dog" "$(head -n 2 "$(text 200 3)")"
  eq "a literal" 'a b' "$(cat "$(literal 'a b')")"
}

test_checksums_match_their_check_values() {
  printf '123456789' >"$TMP/check"
  eq "CRC-32C" "4waSgw==" "$(crc32c_b64 "$TMP/check")"
  eq "CRC-64/NVME" "rosUhgp5mIg=" "$(crc64nvme_b64 "$TMP/check")"
}

test_the_key_of_an_object_follows_its_name() {
  eq "rotated" "$SSEC_KEY2" "$(ssec_key_of ssec2-rotated-a)"
  eq "plain" "$SSEC_KEY" "$(ssec_key_of pend-ssec-a)"
  eq "none" "" "$(ssec_key_of s3-small)"
}

test_a_log_is_read_for_panics_and_errors() {
  printf '%s\n' "thread 'main' panicked at x" 'panic: boom' 'API: SYSTEM()' 'API: https://x' 'Error: disk	gone' \
    'Error: disk	gone' 'at: an error: here' '{"level":"error"}' 'all fine' >"$TMP/log"
  eq "counted" '{"panics":2,"error lines":{"API: SYSTEM()":1,"Error: disk\tgone":2,"at: an error: here":1,"{\"level\":\"error\"}":1}}' \
    "$(scan_log "$TMP/log" | jq -c '.["error lines"] |= (to_entries | sort_by(.key) | from_entries)')"
  run scan_log "$TMP/absent"
  eq "no log is not a clean log" 2 "$CODE"
}

test_each_variant_of_a_request_is_a_kind() {
  eq "a suffix range" "get-object range=suffix" "$(kind_of s3api get-object --bucket b --key k --range bytes=-7 out)"
  eq "a range" "get-object range" "$(kind_of s3api get-object --bucket b --key k --range bytes=5-15 out)"
  eq "anonymous" " anonymous" "$(signed_as anonymous)"
  eq "temporary" " session-token" "$(signed_as a:b:c)"
  eq "signed" "" "$(signed_as a:b)"
}

test_metadata_names_keep_the_case_of_the_server() {
  eq "as sent" '{"Color":"blue"}' \
    "$(printf 'HTTP/1.1 200 OK\r\nX-Amz-Meta-Color: blue\r\n\r\n' | jq -cRs "$HEAD_JQ | .Metadata")"
}


test_a_delete_marker_lists_what_the_server_wrote() {
  eq "a marker" '{"Key":"a b","VersionId":"v","ETag":"","Size":"0","StorageClass":"S","marker":true}' \
    "$(jq -cn -L "$BED" 'include "xml"; {Key: "a+b", VersionId: "v", ETag: "", Size: "0", StorageClass: "S"} | listed_entry(true)')"
  eq "a version" '{"Key":"k","ETag":"e","marker":false}' \
    "$(jq -cn -L "$BED" 'include "xml"; {Key: "k", ETag: "e"} | listed_entry(false)')"
}

test_a_retention_date_reads_as_the_cli_shows_it() {
  local given shown
  while read -r given shown; do
    eq "$given" "\"$shown\"" "$(printf 'x-amz-object-lock-retain-until-date: %s\r\n' "$given" | jq -cRs "$HEAD_JQ | .ObjectLockRetainUntilDate")"
  done <<'DATES'
2031-06-01T00:00:00Z 2031-06-01T00:00:00+00:00
2031-06-01T00:00:00.000Z 2031-06-01T00:00:00+00:00
2031-06-01T01:02:03.120Z 2031-06-01T01:02:03.120000+00:00
DATES
}

test_the_time_of_each_phase_is_added_up() {
  local PHASES=$TMP/phases.a
  : >"$PHASES"
  took "1-write start" "$((${EPOCHREALTIME/./} - 2500000))"
  has "tenths of a second" $'1-write start\t2.5' "$(cat "$PHASES")"
  printf '%s\t%s\n' '1-write start' 1.5 '1-write write: data' 80.0 '3-continue start' 2.0 >"$TMP/phases.a"
  printf '%s\t%s\n' '1-write start' 2.5 '3-continue start' 3.0 '1-write start' 1.0 >"$TMP/phases.b"
  run phase_table "$TMP/phases.a" "$TMP/phases.b"
  eq "by phase, then by kind" "      1.5      3.5       5.0  1-write start
     80.0      0.0      80.0  1-write write: data
      2.0      3.0       5.0  3-continue start
summed over the turns:
      3.5      6.5      10.0  start
     80.0      0.0      80.0  write: data" "$OUT"
}
run_tests
