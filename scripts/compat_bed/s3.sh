#!/usr/bin/env bash
# The S3 client of the compatibility bed: the AWS CLI of the official image (amazon/aws-cli).
#
#   s3.sh <endpoint> <aws arguments...>
#
# Prints one JSON object: the answer ({} when the operation has none), or {"error": "<code>/<HTTP status>"} when the
# server refuses, or {"error": "transport: ..."} when no answer came. Exit 0 for all three; 2 when what the CLI printed
# cannot be judged.
set -euo pipefail
export LC_ALL=C.UTF-8

die() { echo "s3.sh: $1" >&2; exit 2; }
[ $# -ge 2 ] || die "s3.sh <endpoint> <aws arguments...>"
endpoint=$1
shift
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# --debug: the only place where the CLI tells the HTTP status of a refusal
code=0
aws --endpoint-url "$endpoint" --no-verify-ssl --no-cli-pager --output json --debug "$@" >"$work/out" 2>"$work/err" || code=$?

if [ "$code" = 0 ]; then
  [ -s "$work/out" ] || { echo '{}'; exit 0; }
  jq -cs 'if length == 1 and (.[0] | type) == "object" then .[0] else error("not one object") end' "$work/out" 2>/dev/null ||
    die "the answer is not one JSON object"
  exit 0
fi

name=$(sed -n 's/^.*An error occurred (\([^)]*\)) when calling the [A-Za-z0-9]* operation.*$/\1/p' "$work/err" | tail -n 1)
# the request line of the HTTP library ends with the status and the length; a path holds no raw quote or space
status=$(sed -n 's/^.*"[A-Z]* [^ "]* HTTP\/1\.[01]" \([0-9][0-9][0-9]\) [^ ]*$/\1/p' "$work/err" | tail -n 1)
if [ -n "$name" ]; then
  [ -n "$status" ] || die "a refusal ($name) without an HTTP status"
  jq -cn --arg error "$name/$status" '{$error}'
else
  said=$(sed -n 's/^aws: \[ERROR\]: //p' "$work/err" | tail -n 1)
  [ -n "$said" ] || die "the CLI ended with $code and said nothing"
  jq -cn --arg error "transport: ${said:0:160}" '{$error}'
fi
