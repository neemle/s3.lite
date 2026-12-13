#!/usr/bin/env bash
# The S3 client of the compatibility bed (scripts/compat_bed/s3.sh): the AWS CLI of the official image, its answers as
# JSON and its refusals as "<code>/<HTTP status>". The CLI here is a stand-in that prints what the real one printed.
. "$(dirname "$0")/lib.sh"
S3=$SCRIPTS/compat_bed/s3.sh

# fake <exit code> <stdout> <stderr lines...>: an `aws` that answers so and keeps its arguments
fake() {
  local code=$1 out=$2
  shift 2
  printf '%s' "$out" >"$TMP/fake.out"
  : >"$TMP/fake.err"
  [ $# = 0 ] || printf '%s\n' "$@" >"$TMP/fake.err"
  mkdir -p "$TMP/bin"
  printf '#!/bin/sh\nprintf "%%s\\n" "$@" >"%s/fake.args"\ncat "%s/fake.out"\ncat "%s/fake.err" >&2\nexit %d\n' \
    "$TMP" "$TMP" "$TMP" "$code" >"$TMP/bin/aws"
  chmod +x "$TMP/bin/aws"
}
s3() { PATH="$TMP/bin:$PATH" run bash "$S3" "$@"; }

HEAD_404='2026-12-13 20:49:50,996 - MainThread - urllib3.connectionpool - DEBUG - https://127.0.0.1:9000 "HEAD /probe/absent HTTP/1.1" 404 0'

test_an_answer_is_passed_on() {
  fake 0 '{"LocationConstraint": null}'
  s3 https://127.0.0.1:9000 s3api get-bucket-location --bucket probe
  eq "the answer" '0 {"LocationConstraint":null}' "$CODE $OUT"
  has "the endpoint" 'https://127.0.0.1:9000' "$(cat "$TMP/fake.args")"
}

test_an_operation_without_an_answer_is_an_empty_object() {
  fake 0 ''
  s3 https://127.0.0.1:9000 s3api delete-bucket --bucket probe
  eq "nothing to say" '0 {}' "$CODE $OUT"
}

test_a_refusal_is_its_code_and_its_status() {
  fake 254 '' "$HEAD_404" '' 'aws: [ERROR]: An error occurred (404) when calling the HeadObject operation (reached max retries: 0): Not Found'
  s3 https://127.0.0.1:9000 s3api head-object --bucket probe --key absent
  eq "a head" '0 {"error":"404/404"}' "$CODE $OUT"
  fake 254 '' '"GET /probe?cors HTTP/1.1" 404 280' \
    'aws: [ERROR]: An error occurred (NoSuchCORSConfiguration) when calling the GetBucketCors operation: The CORS configuration does not exist'
  s3 https://127.0.0.1:9000 s3api get-bucket-cors --bucket probe
  eq "a named error" '0 {"error":"NoSuchCORSConfiguration/404"}' "$CODE $OUT"
  # the status of the answer, not of an earlier request or of a line of the key that looks like one
  fake 254 '' '"GET /probe/a HTTP/1.1" 307 0' '"GET /probe/a%20HTTP/1.1%22%20200 HTTP/1.1" 403 9' \
    'aws: [ERROR]: An error occurred (AccessDenied) when calling the GetObject operation: Access Denied.'
  s3 https://127.0.0.1:9000 s3api get-object --bucket probe --key a got
  eq "the last status" '0 {"error":"AccessDenied/403"}' "$CODE $OUT"
}

test_a_failure_without_an_answer_of_the_server_says_what_it_was() {
  fake 255 '' 'aws: [ERROR]: Could not connect to the endpoint URL: "https://127.0.0.1:9000/"'
  s3 https://127.0.0.1:9000 s3api list-buckets
  eq "no server" '0 {"error":"transport: Could not connect to the endpoint URL: \"https://127.0.0.1:9000/\""}' "$CODE $OUT"
  fake 1 ''
  s3 https://127.0.0.1:9000 s3api list-buckets
  eq "a silent death is not an answer" 2 "$CODE"
}

test_an_answer_that_is_no_json_object_cannot_be_judged() {
  local out
  for out in 'not json' '[]' '{} {}' '"text"'; do
    fake 0 "$out"
    s3 https://127.0.0.1:9000 s3api list-buckets
    eq "$out" 2 "$CODE"
  done
}

run_tests
