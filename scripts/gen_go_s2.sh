#!/usr/bin/env bash
# Generate the Go-written compression fixtures in tests/fixtures/go_s2/ (klauspost/compress s2, zstd, gzip and
# golang/snappy exactly as Silo/MinIO uses them) with scripts/go_s2/main.go inside the golang container.
#   scripts/gen_go_s2.sh gen              write fixtures + manifest.json
#   scripts/gen_go_s2.sh verify [dir]     let Go decode the files Rust wrote (tests/golden_s2.rs with
#                                         SILO_S2_RUST_OUT=<dir>, default .check/go_s2/rust_out)
# The shared module cache volume silo-gomod must contain klauspost/compress v1.20.4 and golang/snappy v1.0.0
# (see go-src/go.mod); fetch once with:
#   docker run --rm -v silo-gomod:/go/pkg/mod -v <go-src>:/src:ro golang:1.27.4 sh -c 'cd /src && GOFLAGS=-mod=mod go mod download github.com/klauspost/compress'
set -euo pipefail
cd "$(dirname "$0")/.."
export MSYS_NO_PATHCONV=1
SRC="$PWD"; if command -v cygpath >/dev/null 2>&1; then SRC="$(cygpath -w "$PWD")"; fi
cmd="${1:-gen}"
case "$cmd" in
  gen)
    mkdir -p tests/fixtures/go_s2
    rm -f tests/fixtures/go_s2/*
    out="$SRC/tests/fixtures/go_s2"; arg=/out; ro=""
    ;;
  verify)
    d="${2:-.check/go_s2/rust_out}"; mkdir -p "$d"
    if command -v cygpath >/dev/null 2>&1; then out="$(cygpath -w "$(cd "$d" && pwd)")"; else out="$(cd "$d" && pwd)"; fi
    arg=/out; ro=":ro"
    ;;
  *) echo "usage: $0 gen|verify [dir]" >&2; exit 2 ;;
esac
docker run --rm -v "$SRC/scripts/go_s2:/src:ro" -v "$out:/out$ro" -v silo-gomod:/go/pkg/mod -v silo-gocache:/root/.cache/go-build \
  -e GOFLAGS=-mod=mod -e GOPROXY=off -e GOSUMDB=off -e CGO_ENABLED=0 -e GOTOOLCHAIN=local golang:1.27.4 \
  sh -c "cp -r /src /build && cd /build && go run . $cmd $arg"
