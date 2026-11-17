#!/bin/sh
# One signed admin REST call with curl (curl >= 7.75, --aws-sigv4), the single place that talks to /minio/admin/v3 in the smoke suite.
#   admin.sh METHOD PATH [QUERY] [BODYFILE|-]
# env: EP (endpoint), AK, SK, optional ADMIN_REGION (us-east-1), ADMIN_CTYPE (application/octet-stream), ADMIN_OUT (file for the
# response body, default stdout), ADMIN_TIMEOUT (seconds).
# QUERY is the raw, already percent-encoded query string without the '?'. BODYFILE '-' reads the body from stdin.
# The response body (binary safe) goes to ADMIN_OUT or stdout, the last stderr line is "HTTP <status>". Exit code = curl's.
# Bodies that madmin encrypts with the secret key are produced by madmin_enc.py (the caller passes the encrypted file).
set -u
m="$1"; p="$2"; q="${3:-}"; b="${4:-}"
url="$EP$p"; [ -n "$q" ] && url="$url?$q"
tmp=""
if [ "$b" = "-" ]; then tmp=$(mktemp); cat > "$tmp"; b="$tmp"; fi
if [ -n "$b" ]; then
  h=$(sha256sum "$b" | cut -d' ' -f1)
  set -- --data-binary "@$b" -H "Content-Type: ${ADMIN_CTYPE:-application/octet-stream}"
else
  h=e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855
  set --
fi
curl -sS --max-time "${ADMIN_TIMEOUT:-300}" --aws-sigv4 "aws:amz:${ADMIN_REGION:-us-east-1}:s3" --user "$AK:$SK" -X "$m" \
  -H "x-amz-content-sha256: $h" "$@" -o "${ADMIN_OUT:-/dev/stdout}" -w '%{stderr}HTTP %{http_code}\n' "$url"
rc=$?
[ -n "$tmp" ] && rm -f "$tmp"
exit $rc
