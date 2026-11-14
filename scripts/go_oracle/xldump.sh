#!/usr/bin/env bash
# What does the real Go reader see in the xl.meta files of an exported data set?  xldump.sh <data.tar> <out.json> [drive-subdir]
# (go-src stays untouched: the dumping test is compiled into package cmd with `go test -overlay`.)
set -euo pipefail
cd "$(dirname "$0")/../.."
export MSYS_NO_PATHCONV=1
SRC="$PWD"; if command -v cygpath >/dev/null 2>&1; then SRC="$(cygpath -w "$PWD")"; SEP='\'; else SEP='/'; fi
p() { echo "${SRC}${SEP}${1//\//$SEP}"; }
TAR="$1"; OUTJ="$2"; SUB="${3:-}"
vol=s3lite-oracle-xldump-$$
docker volume create $vol >/dev/null
trap 'docker volume rm -f $vol >/dev/null 2>&1' EXIT
docker run --rm -i -v $vol:/data alpine tar -xf - -C /data < "$TAR"
mkdir -p "$(dirname "$OUTJ")"
docker run --rm -v "$(p go-src):/src:ro" -v "$(p scripts/go_oracle):/oracle:ro" -v "$vol:/dd:ro" -v "$(p "$(dirname "$OUTJ")"):/o" \
  -v silo-gomod:/go/pkg/mod -v silo-gocache:/root/.cache/go-build -e CGO_ENABLED=0 -e GOFLAGS=-buildvcs=false \
  -e ORACLE_DATA_DIR="/dd/$SUB" -e ORACLE_XLDUMP_OUT="/o/$(basename "$OUTJ")" \
  -e ORACLE_KMS_KEY="${ORACLE_KMS_KEY:-oracle-key:MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=}" -w /src golang:1.27.4 \
  go test -overlay /oracle/go/overlay.json -count=1 -run TestOracleDumpXLMeta ./cmd/ 2>&1 | tail -15
