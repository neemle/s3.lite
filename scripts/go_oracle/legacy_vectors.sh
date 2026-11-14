#!/usr/bin/env bash
# Regenerates tests/fixtures/go_legacy/vectors.json with the real Go code (go-src stays untouched, the scratch test is compiled
# with go test -overlay): legacy xl.json decoding (LoadOrConvert / getFileInfo) and the format.json V1 -> V2 -> V3 migration.
# Needs .check/golden_go/legacy.tar (scripts/go_oracle/oracle_run.sh legacy-prep legacy). Consumed by tests/legacy_volume.rs.
set -euo pipefail
cd "$(dirname "$0")/../.."
export MSYS_NO_PATHCONV=1
SRC="$PWD"; SEP='/'; if command -v cygpath >/dev/null 2>&1; then SRC="$(cygpath -w "$PWD")"; SEP='\'; fi
p() { echo "${SRC}${SEP}${1//\//$SEP}"; }
vol=s3lite-oracle-x-legacyvec
docker volume rm -f $vol >/dev/null 2>&1 || true
docker volume create $vol >/dev/null
trap 'docker volume rm -f $vol >/dev/null 2>&1' EXIT
mkdir -p tests/fixtures/go_legacy
docker run --rm -i -v $vol:/data alpine tar -xf - -C /data < .check/golden_go/legacy.tar
docker run --rm -v "$(p go-src):/src:ro" -v "$(p scripts/go_oracle):/oracle:ro" -v "$vol:/dd:ro" -v "$(p tests/fixtures/go_legacy):/o" \
  -v silo-gomod:/go/pkg/mod -v silo-gocache:/root/.cache/go-build -e CGO_ENABLED=0 -e GOFLAGS=-buildvcs=false \
  -e ORACLE_DATA_DIR=/dd -e ORACLE_LEGACY_VEC_OUT=/o/vectors.json -w /src golang:1.27.4 \
  go test -overlay /oracle/go/overlay.json -count=1 -run TestOracleLegacyVectors ./cmd/ 2>&1 | tail -15
ls -la tests/fixtures/go_legacy
