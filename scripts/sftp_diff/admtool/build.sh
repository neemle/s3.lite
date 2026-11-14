#!/usr/bin/env bash
# Builds the madmin helper used by scripts/sftp_diff.sh (users, service accounts, bucket creation, object dump) with the
# golang image and the module cache volume silo-gomod (offline). Output: <out-dir>/admtool (default .check/admtool).
#   scripts/sftp_diff/admtool/build.sh [out-dir]   then   ADMTOOL=$PWD/.check/admtool/admtool scripts/sftp_diff.sh
set -euo pipefail
cd "$(dirname "$0")/../../.."
export MSYS_NO_PATHCONV=1
OUT="${1:-.check/admtool}"; mkdir -p "$OUT"
cp scripts/sftp_diff/admtool/main.go "$OUT/main.go"
sed 's#^module .*#module admtool#' go-src/go.mod > "$OUT/go.mod"; cp go-src/go.sum "$OUT/go.sum"
ABS="$PWD"; if command -v cygpath >/dev/null 2>&1; then ABS="$(cygpath -w "$PWD")"; fi
docker run --rm -v silo-gomod:/go/pkg/mod -v silo-gocache:/root/.cache/go-build -v "$ABS/$OUT:/src" -w /src \
  -e GOFLAGS=-mod=mod -e GOPROXY=off -e GOSUMDB=off -e CGO_ENABLED=0 golang:1.27.4 go build -o /src/admtool .
rm -f "$OUT/main.go" "$OUT/go.mod" "$OUT/go.sum"
echo "$OUT/admtool"
