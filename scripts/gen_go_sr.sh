#!/usr/bin/env bash
# Regenerates tests/fixtures/go_sr/cases.json: the JSON the REAL madmin-go v3.0.110 site replication structs (SRStatusInfo, SRInfo,
# SRMetricsSummary, ...) marshal to in the states the server sends them (nil versus made maps) (DOS-83). Needs Docker and the
# silo-gomod volume. The driver tests/fixtures/go_sr/gen/main.go is built inside the go-src module through an overlay.
set -euo pipefail
cd "$(dirname "$0")/.."
export MSYS_NO_PATHCONV=1
W() { if command -v cygpath >/dev/null 2>&1; then cygpath -w "$1"; else echo "$1"; fi; }
ROOT="$PWD"
SCR="$ROOT/.check/sr_diff"
GOIMG=golang:1.27.4
mkdir -p "$SCR" "$ROOT/tests/fixtures/go_sr"
cat > "$SCR/ov.json" <<JSON
{"Replace":{"/src/zz/srgen/main.go":"/gen/main.go"}}
JSON
docker run --rm -v silo-gomod:/go/pkg/mod -v silo-gocache:/root/.cache/go-build \
  -v "$(W "$ROOT/go-src"):/src:ro" -v "$(W "$ROOT/tests/fixtures/go_sr/gen"):/gen:ro" \
  -v "$(W "$SCR/ov.json"):/ov.json:ro" -e GOFLAGS=-mod=mod -e GOPROXY=off "$GOIMG" \
  sh -c 'cd /src && go run -overlay /ov.json ./zz/srgen' > "$SCR/cases.json"
cp "$SCR/cases.json" "$ROOT/tests/fixtures/go_sr/cases.json"
echo "wrote tests/fixtures/go_sr/cases.json ($(wc -c < "$ROOT/tests/fixtures/go_sr/cases.json") bytes)"
