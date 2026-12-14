#!/usr/bin/env bash
# The compatibility bed may not pass where it could not see: a command that failed out of sight must not leave an empty
# result that compares equal, and an answer with a field missing or malformed must not be read as a default. The server,
# `aws` and `curl` are stand-ins.
. "$(dirname "$0")/lib.sh"
BED=$SCRIPTS/compat_bed

mkdir -p "$TMP/bin" "$TMP/fake"
# the stand-in curl answers with $TMP/body and $TMP/headers
cat >"$TMP/bin/curl" <<'EOF'
#!/usr/bin/env bash
headers= body= url=
while [ $# -gt 0 ]; do
  case $1 in -D) headers=$2; shift ;; -o) body=$2; shift ;; https://*) url=$1 ;; esac
  shift
done
[ "$headers" = /dev/null ] || cat "$FAKE/headers" >"$headers" 2>/dev/null
case $url in *'?policy') printf '{}' >"$body" ;; *) cat "$FAKE/body" >"$body" ;; esac
printf 200
EOF
cat >"$TMP/bin/aws" <<'EOF'
#!/usr/bin/env bash
case " $* " in
  *" get-bucket-lifecycle-configuration "*) cat "$FAKE/lifecycle.json" 2>/dev/null || echo '{}' ;;
  *) echo '{}' ;;
esac
EOF
chmod +x "$TMP/bin/curl" "$TMP/bin/aws"
export FAKE=$TMP

# strict <script>: the script in a shell set up as the bed sets itself up, the parts of the bed sourced
strict() {
  rm -f "$TMP/calls"
  run env PATH="$TMP/bin:$PATH" BED="$BED" CALLS="$TMP/calls" PAYLOADS="$TMP" CTX="$TMP/ctx" OPS="$TMP/ops" \
    ENDPOINT=https://127.0.0.1:9000 bash -c '
      set -euo pipefail
      [ ! -f "$BED/strict.sh" ] || . "$BED/strict.sh"
      for part in client payload server admin data observe; do . "$BED/$part.sh"; done
      '"$1"
}
# fails <what>: the last strict run ended in a failure
fails() {
  CHECKS=$((CHECKS + 1))
  [ "$CODE" != 0 ] || fail "$1: passed with
$OUT"
}
reset() { rm -rf "${TMP:?}/ctx"; mkdir -p "$TMP/ctx"; : >"$TMP/ops"; : >"$TMP/headers"; }
body_is() { printf '%s' "$1" >"$TMP/body"; }
# broken <tool>: the tool fails without printing
broken() { printf '#!/bin/sh\nexit 1\n' >"$TMP/fake/$1"; chmod +x "$TMP/fake/$1"; }

# --- exit statuses ----------------------------------------------------------------------------------------------------

test_a_view_that_cannot_be_put_together_fails() {
  reset
  broken cat
  strict 'read_xml() { echo "[\"plain\"]"; }
    bucket_view() { echo "{\"settings\":{}}"; }
    PATH="'"$TMP"'/fake:$PATH"
    s3_view "$(mktemp -d)"'
  fails "no bucket could be read back from its file"
  lacks() { case $OUT in *'"buckets":{}'*) fail "an empty view of one bucket" ;; esac; CHECKS=$((CHECKS + 1)); }
  lacks
  rm "$TMP/fake/cat"
}

test_a_range_is_not_ok_when_its_digests_cannot_be_taken() {
  reset
  broken sha256sum
  strict 'read_back() { printf 0123456789012345678901234567890 >"$6"; echo "{}"; }
    PATH="'"$TMP"'/fake:$PATH"
    body "$(mktemp -d)" a:b bucket key 31'
  fails "both digests failed"
  rm "$TMP/fake/sha256sum"
}

test_a_wrong_range_is_named() {
  reset
  strict 'read_back() { if [ "${7:-}" = --range ]; then printf wrong >"$6"; else printf 0123456789012345678901234567890 >"$6"; fi; echo "{}"; }
    body "$(mktemp -d)" a:b bucket key 31'
  has "named" '"bytes=5-15":"WRONG BYTES"' "$OUT"
}

test_a_substitution_that_fails_stops_the_bed() {
  strict 'show() { echo "got $(false)"; }
    show
    echo reached'
  fails "a failed substitution in an argument"
  case $OUT in *reached*) fail "it went on: $OUT" ;; esac
  CHECKS=$((CHECKS + 1))
}

test_no_part_of_the_bed_hides_an_exit_status() {
  local found
  # a process substitution has no status, and a substitution inside a condition loses it
  found=$(grep -nE '(^|[^$<])<\(|>\(|^[[:space:]]*(if|elif|while)\b.*\$\([^(]|\[ [^]]*\$\([^(]' \
    "$BED"/{client,server,payload,admin,data,observe,sites,bed,drives}.sh "$BED/run.sh" | grep -v '^[^:]*:[0-9]*:[[:space:]]*#')
  eq "places" "" "$found"
}

test_planted_records_are_not_taken_as_whole_when_they_cannot_be_hashed() {
  mkdir -p "$TMP/drive"
  bash "$BED/drives.sh" plant "$TMP/drive"
  printf other >"$TMP/drive/.minio.sys/bed-feature/records.msgp"
  broken sha256sum
  run env PATH="$TMP/fake:$PATH" bash "$BED/drives.sh" damage "$TMP/drive"
  CHECKS=$((CHECKS + 1))
  [ "$CODE" != 0 ] || fail "a changed record passed"
  rm "$TMP/fake/sha256sum"
}

test_two_empty_observations_are_not_equal() {
  local content
  for content in '{}' 'null' '{"identities":{},"buckets":{},"uploads":{},"admin":{}}'; do
    printf '%s' "$content" >"$TMP/a.json"
    run bash "$BED/judge.sh" look ours 2-takeover "$TMP/a.json" "$TMP/a.json"
    eq "$content" 2 "$CODE"
  done
}

# --- fields of answers ------------------------------------------------------------------------------------------------

test_a_multipart_answer_without_its_field_stops_the_bed() {
  reset
  strict 'api() { echo "{}"; }
    start_upload up label bucket key noise 1 - 0
    echo reached'
  fails "a created upload without an UploadId"
  reset
  strict 'api() { case " $* " in *" create-multipart-upload "*) echo "{\"UploadId\":\"u\"}" ;; *) echo "{}" ;; esac; }
    start_upload up label bucket key noise 1 - 0
    add_part up label 10
    echo reached'
  fails "a stored part without an ETag"
  reset
  strict 'api() { echo "{\"error\":\"AccessDenied/403\"}"; }
    start_upload up label bucket key noise 1 - 0
    add_part up label 10
    echo reached'
  eq "a refusal is a finding, not an end" 0 "$CODE"
}

test_temporary_credentials_without_their_fields_stop_the_bed() {
  local answer
  for answer in '{}' '{"Credentials":{"AccessKeyId":"a","SecretAccessKey":"b"}}'; do
    reset
    strict "api() { printf '%s' '$answer'; }
      sts label a b
      echo reached"
    fails "$answer"
  done
}

test_the_helper_has_to_be_set_up() {
  reset
  strict 'server_start() { SERVER_PID=1; }; server_wait() { :; }
    env_of() { echo original; }; binary_of() { echo x; }; admin_of() { echo none; }
    api() { case " $* " in *put-bucket-versioning*) echo "{\"error\":\"AccessDenied/403\"}" ;; *) echo "{}" ;; esac; }
    DIR=$CTX ROOT_DIR=$CTX
    eval "$(sed -n "/^start_helper() {/,/^}/p" "$BED/bed.sh")"
    start_helper
    echo reached'
  fails "the versioning of the replication target was refused"
}

test_an_xml_answer_with_anything_beside_its_document_is_refused() {
  local document
  for document in '<T><A>1</A></T>stray' 'stray<T><A>1</A></T>' '<T>stray<A>1</A></T>' '<T><A>1</A>stray</T>' \
    '<T><A/>stray</T>' '<T><A>a & b</A></T>' '<T><A>&nbsp;</A></T>' '<?xml version="1.0"?>x<T/>'; do
    run jq -cRs -L "$BED" 'include "xml"; xml' <<<"$document"
    CHECKS=$((CHECKS + 1))
    [ "$CODE" != 0 ] || fail "read as a document: $document -> $OUT"
  done
  run jq -cRs -L "$BED" 'include "xml"; xml' <<<'<T> <A>&#x41;&#66;&amp;lt;</A> </T>'
  eq "character references" '{"A":"AB&lt;"}' "$OUT"
}

test_an_answer_that_is_not_utf8_is_refused() {
  reset
  printf '<T><A>\377</A></T>' >"$TMP/body"
  strict 'read_xml "$ENDPOINT" a:b "/b?tagging" xml get-bucket-tagging --bucket b'
  fails "bytes that are not text"
}

test_a_lifecycle_answer_keeps_its_header() {
  reset
  body_is '<LifecycleConfiguration><Rule><ID>r</ID></Rule></LifecycleConfiguration>'
  printf 'HTTP/1.1 200 OK\r\nX-Amz-Transition-Default-Minimum-Object-Size: all_storage_classes_128K\r\n\r\n' >"$TMP/headers"
  echo '{"TransitionDefaultMinimumObjectSize":"all_storage_classes_128K"}' >"$TMP/lifecycle.json"
  strict 'settings b'
  has "kept" '"TransitionDefaultMinimumObjectSize":"all_storage_classes_128K"' "$OUT"
  rm "$TMP/lifecycle.json"
}

listing() {
  reset
  body_is "<ListVersionsResult>$1</ListVersionsResult>"
  strict 'all_versions b "$CTX/listed"; cat "$CTX/listed"'
}
VERSION='<Version><Key>sp+ace%2B</Key><VersionId>v</VersionId><IsLatest>false</IsLatest></Version>'

test_names_are_decoded_only_when_the_answer_says_so() {
  listing "<IsTruncated>false</IsTruncated><EncodingType>url</EncodingType>$VERSION"
  has "declared" '"Key":"sp ace+"' "$OUT"
  listing "<IsTruncated>false</IsTruncated>$VERSION"
  has "not declared" '"Key":"sp+ace%2B"' "$OUT"
}

test_a_listing_without_a_required_field_is_refused() {
  local broken_listing
  for broken_listing in \
    '<IsTruncated>false</IsTruncated><Version><Key>k</Key><VersionId>v</VersionId></Version>' \
    '<IsTruncated>false</IsTruncated><Version><Key>k</Key><IsLatest>true</IsLatest></Version>' \
    '<IsTruncated>false</IsTruncated><Version><VersionId>v</VersionId><IsLatest>true</IsLatest></Version>' \
    '<IsTruncated>false</IsTruncated><Version><Key>k</Key><VersionId>v</VersionId><IsLatest>yes</IsLatest></Version>' \
    "$VERSION" \
    "<IsTruncated>true</IsTruncated>$VERSION"; do
    listing "$broken_listing"
    fails "$broken_listing"
  done
}

run_tests
