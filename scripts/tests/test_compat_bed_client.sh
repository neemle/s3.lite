#!/usr/bin/env bash
# The client of the compatibility bed (scripts/compat_bed/client.sh): which transport a call takes, what it is counted as,
# and that no kind of call escapes the AWS CLI. `aws` and `curl` are stand-ins that answer as the real ones did.
. "$(dirname "$0")/lib.sh"
CLIENT=$SCRIPTS/compat_bed/client.sh

mkdir -p "$TMP/bin"
# the stand-in CLI answers from $TMP/cli.json; with $TMP/cli.error it refuses with that "<code> <status>"
cat >"$TMP/bin/aws" <<'EOF'
#!/usr/bin/env bash
echo "$*" >>"$FAKE/cli.args"
out=; for last; do out=$last; done
case " $* " in *" get-object "*) cat "$FAKE/body" >"$out" 2>/dev/null ;; esac
if [ -f "$FAKE/cli.stderr" ]; then
  cat "$FAKE/cli.stderr" >&2
  exit 254
fi
if [ -f "$FAKE/cli.error" ]; then
  read -r code status <"$FAKE/cli.error"
  echo "\"GET /b/k HTTP/1.1\" $status 10" >&2
  echo "aws: [ERROR]: An error occurred ($code) when calling the GetObject operation: no" >&2
  exit 254
fi
cat "$FAKE/cli.json"
EOF
# the stand-in curl writes the headers of $TMP/headers and the body of $TMP/body, and prints the status of $TMP/status
cat >"$TMP/bin/curl" <<'EOF'
#!/usr/bin/env bash
echo "$*" >>"$FAKE/curl.args"
headers= body=
while [ $# -gt 0 ]; do
  case $1 in -D) headers=$2; shift ;; -o) body=$2; shift ;; esac
  shift
done
cat "$FAKE/headers" >"$headers"
cat "$FAKE/body" >"$body" 2>/dev/null
cat "$FAKE/status"
EOF
chmod +x "$TMP/bin/aws" "$TMP/bin/curl"
export FAKE=$TMP

# client <function and arguments...> in a shell of its own, under the failure rules of the bed, with the stand-ins and a
# fresh call list unless KEEP is set
client() {
  [ -n "${KEEP:-}" ] || rm -f "$TMP/calls"
  run env PATH="$TMP/bin:$PATH" CALLS="$TMP/calls" bash -c '. "${0%/*}/strict.sh"; . "$0"; "$@"' "$CLIENT" "$@"
}
answer() { printf '%s' "$1" >"$TMP/cli.json"; rm -f "$TMP/cli.error"; }
http() { printf '%s\r\n' "HTTP/1.1 $1 X" "${@:2}" '' >"$TMP/headers"; printf '%s' "$1" >"$TMP/status"; }
kinds() { cut -f1,2 "$TMP/calls" | sort | tr '\t' ' '; }

E=https://127.0.0.1:9000

test_a_kind_is_the_operation_and_what_shapes_its_request() {
  client kind_of s3api put-object --bucket b --key k --body /p --metadata a=1 --server-side-encryption aws:kms
  eq "names, and the mode of encryption" "put-object body metadata server-side-encryption=aws:kms" "$OUT"
  client kind_of s3api get-object --bucket b --key k --version-id v --range bytes=1-2 --sse-customer-algorithm AES256 \
    --sse-customer-key x got
  eq "a versioned range with a customer key" "get-object range sse-customer-algorithm=AES256 sse-customer-key version-id" "$OUT"
  client kind_of s3api list-objects --bucket b --delimiter / --no-paginate
  eq "a listing form" "list-objects delimiter no-paginate" "$OUT"
  client kind_of sts assume-role --role-arn a --role-session-name b --duration-seconds 1
  eq "another service" "sts:assume-role duration-seconds role-arn role-session-name" "$OUT"
}

test_a_write_goes_through_the_cli_and_is_counted() {
  answer '{"ETag":"e"}'
  client api "$E" u:p s3api put-object --bucket b --key k --body /p
  eq "the answer" '0 {"ETag":"e"}' "$CODE $OUT"
  eq "counted" "cli put-object body" "$(kinds)"
  answer ''
  client api "$E" u:p:token s3api delete-object --bucket b --key k
  eq "an answer of nothing" '0 {}' "$CODE $OUT"
}

test_a_read_back_takes_the_cli_once_for_each_kind_and_curl_after_it() {
  answer '{"ContentLength":6,"ETag":"\"e\"","Metadata":{"color":"blue"},"LastModified":"2026-12-13T20:49:42+00:00"}'
  http 200 'Content-Length: 6' 'ETag: "e"' 'x-amz-meta-color: blue' 'Last-Modified: Sun, 13 Dec 2026 20:49:42 GMT'
  client head_object "$E" u:p b k
  eq "the first is checked against the CLI" "0 cli head-object
curl head-object" "$CODE $(kinds)"
  local first=$OUT
  KEEP=1 client head_object "$E" u:p b k2
  eq "the second is curl alone" "cli head-object
curl head-object
curl head-object" "$(kinds)"
  eq "and reads the same" "$first" "$OUT"
  eq "as the CLI shows it" '{"ContentLength":6,"ETag":"\"e\"","LastModified":"2026-12-13T20:49:42+00:00","Metadata":{"color":"blue"}}' "$OUT"
}

test_curl_and_the_cli_that_disagree_fail_the_bed() {
  answer '{"ContentLength":6,"Metadata":{}}'
  http 200 'Content-Length: 7'
  client head_object "$E" u:p b k
  eq "exit" 3 "$CODE"
  has "says what" 'differ' "$OUT"
}

test_an_error_answer_is_a_kind_of_its_own() {
  answer '{"ContentLength":0,"Metadata":{}}'
  http 200 'Content-Length: 0'
  client head_object "$E" u:p b k
  http 404
  echo '404 404' >"$TMP/cli.error"
  KEEP=1 client head_object "$E" u:p b absent
  eq "the refusal" '0 {"error":"404/404"}' "$CODE $OUT"
  eq "asked of the CLI too" 2 "$(grep -c '^cli' "$TMP/calls")"
}

test_a_kind_without_a_cli_call_is_named_and_fails() {
  printf 'cli\tput-object\tok\ncurl\tput-object\tok\ncurl\thead-object\tok\n' >"$TMP/calls"
  KEEP=1 client coverage_of_calls
  eq "exit" 1 "$CODE"
  has "names it" 'no AWS CLI call: head-object' "$OUT"
  has "counts by kind" 'put-object' "$OUT"
  printf 'cli\thead-object\tok\ncurl\thead-object\t404/404\n' >"$TMP/calls"
  KEEP=1 client coverage_of_calls
  eq "an error answer the CLI never saw" 1 "$CODE"
  printf 'cli\thead-object\tok\ncurl\thead-object\tok\n' >"$TMP/calls"
  KEEP=1 client coverage_of_calls
  eq "all covered" 0 "$CODE"
  : >"$TMP/calls"
  KEEP=1 client coverage_of_calls
  eq "no call at all is not a pass" 1 "$CODE"
}

test_a_path_is_encoded_name_by_name() {
  client url_path 'uni/ü/sp ace+%25&=x'
  eq "path" 'uni/%C3%BC/sp%20ace%2B%2525%26%3Dx' "$OUT"
}


refused() {
  printf '%s\n' "$@" >"$TMP/cli.stderr"
}

test_a_refusal_of_the_cli_is_its_code_and_the_status_of_the_last_answer() {
  answer '{}'
  echo 'AccessDenied 403' >"$TMP/cli.error"
  client cli "$E" u:p s3api get-object --bucket b --key a got
  eq "a named error" '0 {"error":"AccessDenied/403"}' "$CODE $OUT"
  refused '"GET /b/a HTTP/1.1" 307 0' '"GET /b/a%20HTTP/1.1%22%20200 HTTP/1.1" 403 9' \
    'aws: [ERROR]: An error occurred (AccessDenied) when calling the GetObject operation: Access Denied.'
  client cli "$E" u:p s3api get-object --bucket b --key a got
  eq "the last status, not one in the name of the key" '0 {"error":"AccessDenied/403"}' "$CODE $OUT"
  refused 'aws: [ERROR]: Could not connect to the endpoint URL: "https://127.0.0.1:9000/"'
  client cli "$E" u:p s3api list-buckets
  eq "no server" '0 {"error":"transport: Could not connect to the endpoint URL: \"https://127.0.0.1:9000/\""}' "$CODE $OUT"
  refused ''
  client cli "$E" u:p s3api list-buckets
  eq "a silent death is not an answer" 2 "$CODE"
  refused 'aws: [ERROR]: An error occurred (NoSuchKey) when calling the GetObject operation: no'
  client cli "$E" u:p s3api get-object --bucket b --key a got
  eq "a refusal without a status cannot be judged" 2 "$CODE"
  rm -f "$TMP/cli.stderr"
}

test_an_answer_that_is_no_json_object_cannot_be_judged() {
  local out
  for out in 'not json' '[]' '{} {}' '"text"'; do
    answer "$out"
    client cli "$E" u:p s3api list-buckets
    eq "$out" 2 "$CODE"
  done
}

test_an_anonymous_call_signs_nothing() {
  answer '{}'
  : >"$TMP/cli.args"
  client cli "$E" anonymous s3api list-buckets
  has "told the CLI" '--no-sign-request' "$(cat "$TMP/cli.args")"
}
run_tests
