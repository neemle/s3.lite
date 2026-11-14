#!/usr/bin/env bash
# Regenerates tests/fixtures/go_sqlparse/cases.json: the verdict and error text of the REAL Go
# internal/s3select/sql.ParseSelectStatement for a corpus of valid and malformed queries (DOS-83, S3 Select parity).
# Needs Docker and the silo-gomod volume (module cache). The driver is tests/fixtures/go_sqlparse/gen/main.go, built
# inside the go-src module through an overlay (nothing is written into go-src).
set -euo pipefail
cd "$(dirname "$0")/.."
export MSYS_NO_PATHCONV=1
W() { if command -v cygpath >/dev/null 2>&1; then cygpath -w "$1"; else echo "$1"; fi; }
ROOT="$PWD"
SCR="$ROOT/.check/sqlparse_diff"
GOIMG=golang:1.27.4
mkdir -p "$SCR" "$ROOT/tests/fixtures/go_sqlparse"
cat > "$SCR/ov.json" <<JSON
{"Replace":{"/src/zz/sqlgen/main.go":"/gen/main.go"}}
JSON
docker run --rm -v silo-gomod:/go/pkg/mod -v silo-gocache:/root/.cache/go-build \
  -v "$(W "$ROOT/go-src"):/src:ro" -v "$(W "$ROOT/tests/fixtures/go_sqlparse/gen"):/gen:ro" \
  -v "$(W "$SCR/ov.json"):/ov.json:ro" -e GOFLAGS=-mod=mod -e GOPROXY=off "$GOIMG" \
  sh -c 'cd /src && go run -overlay /ov.json ./zz/sqlgen' > "$SCR/cases.json"
cp "$SCR/cases.json" "$ROOT/tests/fixtures/go_sqlparse/cases.json"
echo "wrote tests/fixtures/go_sqlparse/cases.json ($(wc -c < "$ROOT/tests/fixtures/go_sqlparse/cases.json") bytes)"
