#!/usr/bin/env bash
# Regenerates tests/fixtures/go_dnssrv/cases.json: what the real Go pure resolver (net.Resolver.LookupSRV) returns / reports for scripted
# DNS answers (priorities, response codes, malformed targets) (DOS-83, LDAP srv_record_name). Needs Docker and the silo-gomod volume.
# The driver tests/fixtures/go_dnssrv/gen/main.go is built inside the go-src module through an overlay.
set -euo pipefail
cd "$(dirname "$0")/.."
export MSYS_NO_PATHCONV=1
W() { if command -v cygpath >/dev/null 2>&1; then cygpath -w "$1"; else echo "$1"; fi; }
ROOT="$PWD"
SCR="$ROOT/.check/dnssrv_diff"
GOIMG=golang:1.27.4
mkdir -p "$SCR" "$ROOT/tests/fixtures/go_dnssrv"
cat > "$SCR/ov.json" <<JSON
{"Replace":{"/src/zz/dnssrvgen/main.go":"/gen/main.go"}}
JSON
docker run --rm -v silo-gomod:/go/pkg/mod -v silo-gocache:/root/.cache/go-build \
  -v "$(W "$ROOT/go-src"):/src:ro" -v "$(W "$ROOT/tests/fixtures/go_dnssrv/gen"):/gen:ro" \
  -v "$(W "$SCR/ov.json"):/ov.json:ro" -e GOFLAGS=-mod=mod -e GOPROXY=off "$GOIMG" \
  sh -c 'cd /src && go run -overlay /ov.json ./zz/dnssrvgen' > "$SCR/cases.json"
cp "$SCR/cases.json" "$ROOT/tests/fixtures/go_dnssrv/cases.json"
echo "wrote tests/fixtures/go_dnssrv/cases.json ($(wc -c < "$ROOT/tests/fixtures/go_dnssrv/cases.json") bytes)"
