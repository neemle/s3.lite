#!/usr/bin/env bash
# Regenerates tests/fixtures/go_s3select_e2e/cases.json: ~1000 SelectObjectContent requests (objects + request bodies + the decoded event
# stream or error response of the REAL Go server, .check/go_bin/silo-go) for tests/s3select_e2e_go.rs (DOS-83).
# Needs Docker, the silo-gomod volume (the Go driver blobs/main.go makes the zstd / lz4 / s2 test objects), the s3lite-oracle-py image
# (python with botocore) and the oracle binary. Own network / container / port: s3lite-e2e-net, s3lite-e2e-go, 20390.
set -euo pipefail
cd "$(dirname "$0")/.."
export MSYS_NO_PATHCONV=1
W() { if command -v cygpath >/dev/null 2>&1; then cygpath -w "$1"; else echo "$1"; fi; }
ROOT="$PWD"
GEN="$ROOT/tests/fixtures/go_s3select_e2e/gen"
SCR="$ROOT/.check/s3select_e2e"
mkdir -p "$SCR/blobs"
cat > "$SCR/ov.json" <<JSON
{"Replace":{"/src/zz/blobgen/main.go":"/gen/main.go"}}
JSON
docker run --rm -v silo-gomod:/go/pkg/mod -v silo-gocache:/root/.cache/go-build -v "$(W "$ROOT/go-src"):/src:ro" \
  -v "$(W "$GEN/blobs"):/gen:ro" -v "$(W "$SCR/ov.json"):/ov.json:ro" -e GOFLAGS=-mod=mod -e GOPROXY=off golang:1.27.4 \
  sh -c 'cd /src && go run -overlay /ov.json ./zz/blobgen' > "$SCR/blobs.json"
cp "$GEN/select_probe.py" "$GEN/probe_extra.py" "$GEN/probe_left.py" "$SCR/"
# E2E_OUT (default: the fixture directory) and E2E_FILTER=0 (keep the racy and documented cases) are for exploring
OUT="${E2E_OUT:-$ROOT/tests/fixtures/go_s3select_e2e}"
mkdir -p "$OUT"
docker network create s3lite-e2e-net >/dev/null 2>&1 || true
docker rm -f s3lite-e2e-go >/dev/null 2>&1 || true
docker run -d --name s3lite-e2e-go --network s3lite-e2e-net -p 127.0.0.1:20390:9000 -v "$(W "$ROOT/.check/go_bin"):/bin/gobin:ro" \
  -e MINIO_ROOT_USER=minioadmin -e MINIO_ROOT_PASSWORD=minioadmin -e MINIO_BROWSER=off alpine \
  /bin/gobin/silo-go server /tmp/data --address :9000 --console-address :9001 >/dev/null
for i in $(seq 1 60); do curl -s -o /dev/null http://127.0.0.1:20390/minio/health/ready && break; sleep 1; done
# the probe compares two servers; both arguments are the oracle here, only the dump of the Go answers is used
docker run --rm --network s3lite-e2e-net -e DUMP=/o/cases.json -v "$(W "$SCR"):/p:ro" -v "$(W "$OUT"):/o" \
  --entrypoint python s3lite-oracle-py /p/select_probe.py http://s3lite-e2e-go:9000 http://s3lite-e2e-go:9000 | tee "$SCR/probe.log" | tail -1
docker rm -f s3lite-e2e-go >/dev/null
if [ "${E2E_FILTER:-1}" != 0 ]; then
  # the codec fixture (what pgzip / lz4 / zstd / pbzip2 answer for the objects of this dump) is written from the whole dump
  # and cut down by the filter to the objects that stay
  bash "$ROOT/scripts/gen_go_codecs.sh" "$OUT/cases.json"
  python "$(W "$GEN/filter.py")" "$(W "$OUT/cases.json")"
fi
