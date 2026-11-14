#!/usr/bin/env bash
# Regenerates tests/fixtures/go_s3select_req/cases.json: the error code / message the REAL Go internal/s3select.NewS3Select gives for a table of
# SelectObjectContent request bodies (DOS-83, S3 Select parity). Needs Docker and the silo-gomod volume. The driver
# tests/fixtures/go_s3select_req/gen/main.go is built inside the go-src module through an overlay (nothing is written into go-src).
set -euo pipefail
cd "$(dirname "$0")/.."
export MSYS_NO_PATHCONV=1
W() { if command -v cygpath >/dev/null 2>&1; then cygpath -w "$1"; else echo "$1"; fi; }
ROOT="$PWD"
SCR="$ROOT/.check/s3select_req_diff"
GOIMG=golang:1.27.4
mkdir -p "$SCR" "$ROOT/tests/fixtures/go_s3select_req"
cat > "$SCR/ov.json" <<JSON
{"Replace":{"/src/zz/reqgen/main.go":"/gen/main.go"}}
JSON
docker run --rm -v silo-gomod:/go/pkg/mod -v silo-gocache:/root/.cache/go-build \
  -v "$(W "$ROOT/go-src"):/src:ro" -v "$(W "$ROOT/tests/fixtures/go_s3select_req/gen"):/gen:ro" \
  -v "$(W "$SCR/ov.json"):/ov.json:ro" -e GOFLAGS=-mod=mod -e GOPROXY=off "$GOIMG" \
  sh -c 'cd /src && go run -overlay /ov.json ./zz/reqgen' > "$SCR/cases.json"
cp "$SCR/cases.json" "$ROOT/tests/fixtures/go_s3select_req/cases.json"
echo "wrote tests/fixtures/go_s3select_req/cases.json ($(wc -c < "$ROOT/tests/fixtures/go_s3select_req/cases.json") bytes)"
