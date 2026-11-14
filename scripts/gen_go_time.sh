#!/usr/bin/env bash
# Regenerates tests/fixtures/go_time/cases.json: what Go's time / encoding/json / encoding/xml / tinylib msgp make of a
# table of instants (DOS-83: Go zero time vs the Unix epoch). Needs Docker and the silo-gomod volume (module cache).
# The driver is tests/fixtures/go_time/gen/main.go, built inside the go-src module through an overlay.
set -euo pipefail
cd "$(dirname "$0")/.."
export MSYS_NO_PATHCONV=1
W() { if command -v cygpath >/dev/null 2>&1; then cygpath -w "$1"; else echo "$1"; fi; }
ROOT="$PWD"
SCR="$ROOT/.check/time_diff"
GOIMG=golang:1.27.4
mkdir -p "$SCR" "$ROOT/tests/fixtures/go_time"
cat > "$SCR/ov.json" <<JSON
{"Replace":{"/src/zz/timegen/main.go":"/gen/main.go"}}
JSON
docker run --rm -v silo-gomod:/go/pkg/mod -v silo-gocache:/root/.cache/go-build \
  -v "$(W "$ROOT/go-src"):/src:ro" -v "$(W "$ROOT/tests/fixtures/go_time/gen"):/gen:ro" \
  -v "$(W "$SCR/ov.json"):/ov.json:ro" -e GOFLAGS=-mod=mod -e GOPROXY=off "$GOIMG" \
  sh -c 'cd /src && go run -overlay /ov.json ./zz/timegen' > "$SCR/cases.json"
cp "$SCR/cases.json" "$ROOT/tests/fixtures/go_time/cases.json"
echo "wrote tests/fixtures/go_time/cases.json ($(wc -c < "$ROOT/tests/fixtures/go_time/cases.json") bytes)"
