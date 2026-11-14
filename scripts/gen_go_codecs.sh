#!/usr/bin/env bash
# Regenerates tests/fixtures/go_s3select_codecs/{fuzz.json,answers.tsv}: what the real Go decompressors of S3 Select (pgzip,
# pierrec/lz4, klauspost zstd with the select options, cosnicolaou/pbzip2) answer for every compressed object of the S3 Select
# end to end fixture (tests/fixtures/go_s3select_e2e/cases.json) and for damaged copies of some of them (fuzz.json): bytes,
# crc32 of the bytes, bytes read from the source, error text (DOS-83).
# Needs Docker, the silo-gomod volume and go-src (read only). usage: gen_go_codecs.sh [cases.json]
set -euo pipefail
cd "$(dirname "$0")/.."
export MSYS_NO_PATHCONV=1
W() { if command -v cygpath >/dev/null 2>&1; then cygpath -w "$1"; else echo "$1"; fi; }
ROOT="$PWD"
FX="${1:-$ROOT/tests/fixtures/go_s3select_e2e/cases.json}"
DIR="$ROOT/tests/fixtures/go_s3select_codecs"
SCR="$ROOT/.check/s3select_codecs"
mkdir -p "$SCR"
python "$(W "$DIR/gen/mkfuzz.py")" "$(W "$FX")" "$(W "$DIR/fuzz.json")"
cat > "$SCR/ov.json" <<JSON
{"Replace":{"/src/zz/codecs/main.go":"/gen/main.go"}}
JSON
go_codecs() {
  docker run --rm -v silo-gomod:/go/pkg/mod -v silo-gocache:/root/.cache/go-build -v "$(W "$ROOT/go-src"):/src:ro" \
    -v "$(W "$DIR/gen"):/gen:ro" -v "$(W "$SCR/ov.json"):/ov.json:ro" -v "$(W "$1"):/cases.json:ro" \
    -e GOFLAGS=-mod=mod -e GOPROXY=off golang:1.27.4 sh -c 'cd /src && go run -overlay /ov.json ./zz/codecs /cases.json'
}
{ go_codecs "$FX"; go_codecs "$DIR/fuzz.json"; } > "$DIR/answers.tsv"
wc -l "$DIR/answers.tsv"
