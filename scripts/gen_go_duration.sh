#!/usr/bin/env bash
# Regenerates tests/fixtures/go_duration/cases.json: what Go's time.ParseDuration and the time.Duration methods (String, Seconds,
# Minutes, Hours, Milliseconds, Microseconds, Abs, Truncate, Round) make of tables of strings and int64 values (DOS-83: signed durations).
# Needs Docker and the silo-gomod volume (module cache). The driver is tests/fixtures/go_duration/gen/main.go, built inside the go-src module through an overlay.
set -euo pipefail
cd "$(dirname "$0")/.."
export MSYS_NO_PATHCONV=1
W() { if command -v cygpath >/dev/null 2>&1; then cygpath -w "$1"; else echo "$1"; fi; }
ROOT="$PWD"
SCR="$ROOT/.check/duration_diff"
GOIMG=golang:1.27.4
mkdir -p "$SCR" "$ROOT/tests/fixtures/go_duration"
cat > "$SCR/ov.json" <<JSON
{"Replace":{"/src/zz/durgen/main.go":"/gen/main.go"}}
JSON
docker run --rm -v silo-gomod:/go/pkg/mod -v silo-gocache:/root/.cache/go-build \
  -v "$(W "$ROOT/go-src"):/src:ro" -v "$(W "$ROOT/tests/fixtures/go_duration/gen"):/gen:ro" \
  -v "$(W "$SCR/ov.json"):/ov.json:ro" -e GOFLAGS=-mod=mod -e GOPROXY=off "$GOIMG" \
  sh -c 'cd /src && go run -overlay /ov.json ./zz/durgen' > "$SCR/cases.json"
cp "$SCR/cases.json" "$ROOT/tests/fixtures/go_duration/cases.json"
echo "wrote tests/fixtures/go_duration/cases.json ($(wc -c < "$ROOT/tests/fixtures/go_duration/cases.json") bytes)"
