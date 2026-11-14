#!/usr/bin/env bash
# Regenerates tests/fixtures/go_jwtclaims/cases.json: HS512 session tokens signed by the REAL internal/auth.JWTSignWithAccessKey for claim
# maps with unsorted / nested keys (encoding/json sorts map keys at every level) (DOS-83). Needs Docker and the silo-gomod volume.
# The driver tests/fixtures/go_jwtclaims/gen/main.go is built inside the go-src module through an overlay.
set -euo pipefail
cd "$(dirname "$0")/.."
export MSYS_NO_PATHCONV=1
W() { if command -v cygpath >/dev/null 2>&1; then cygpath -w "$1"; else echo "$1"; fi; }
ROOT="$PWD"
SCR="$ROOT/.check/jwt_claims"
GOIMG=golang:1.27.4
mkdir -p "$SCR" "$ROOT/tests/fixtures/go_jwtclaims"
cat > "$SCR/ov.json" <<JSON
{"Replace":{"/src/zz/jwtgen/main.go":"/gen/main.go"}}
JSON
docker run --rm -v silo-gomod:/go/pkg/mod -v silo-gocache:/root/.cache/go-build \
  -v "$(W "$ROOT/go-src"):/src:ro" -v "$(W "$ROOT/tests/fixtures/go_jwtclaims/gen"):/gen:ro" \
  -v "$(W "$SCR/ov.json"):/ov.json:ro" -e GOFLAGS=-mod=mod -e GOPROXY=off "$GOIMG" \
  sh -c 'cd /src && go run -overlay /ov.json ./zz/jwtgen' > "$SCR/cases.json"
cp "$SCR/cases.json" "$ROOT/tests/fixtures/go_jwtclaims/cases.json"
echo "wrote tests/fixtures/go_jwtclaims/cases.json ($(wc -c < "$ROOT/tests/fixtures/go_jwtclaims/cases.json") bytes)"
