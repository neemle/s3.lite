#!/usr/bin/env bash
# Regenerate the Go oracle end to end in Docker (DOS-83): build the Go s3.lite reference from go-src, run it (single drive and
# 4 drives), populate it with boto3 + madmin, capture a Go-side manifest, stop it cleanly and export the data directories.
#
#   scripts/gen_go_oracle.sh            # everything (scenarios: single four fourbig)
#   SCENARIOS="single" scripts/gen_go_oracle.sh
#   REBUILD=1 scripts/gen_go_oracle.sh  # force rebuilding the Go binaries
#
# Outputs (all outside go-src; go-src is mounted read-only):
#   .check/go_bin/silo-go, .check/go_bin/oracle-admin           Go server and madmin helper (linux/amd64, CGO_ENABLED=0)
#   .check/golden_go/<scn>.tar, .check/golden_go/<scn>/         raw data directories of the stopped Go server
#   .check/golden_go/<scn>.manifest.json, <scn>.admin.json      what boto3 / madmin saw on the Go server
#   tests/fixtures/go_oracle/<scn>.tar.gz (+ .manifest.json)    committed fixtures (scenarios other than fourbig)
#   tests/fixtures/go_oracle/go_vectors.json                    Go-captured msgp byte vectors (tests/golden_go_vectors.rs)
set -euo pipefail
cd "$(dirname "$0")/.."
export MSYS_NO_PATHCONV=1
SRC="$PWD"
if command -v cygpath >/dev/null 2>&1; then SRC="$(cygpath -w "$PWD")"; SEP='\'; else SEP='/'; fi
p() { echo "${SRC}${SEP}${1//\//$SEP}"; }

GOVER="$(awk '/^go /{print $2}' go-src/go.mod)"
GOIMG="golang:${GOVER}"
NET=s3lite-oracle-net
SCENARIOS="${SCENARIOS:-single four fourbig}"
PORT_BASE="${PORT_BASE:-49400}"
KMSKEY="oracle-key:MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY="   # base64 of 0123456789abcdef0123456789abcdef
OUT=.check/golden_go
FIX=tests/fixtures/go_oracle
mkdir -p .check/go_bin "$OUT" "$FIX" .check/go_vectors/out

docker network inspect $NET >/dev/null 2>&1 || docker network create $NET >/dev/null

gorun() { # gorun <extra docker args...> -- <cmd...>
  docker run --rm -v "$(p go-src):/src:ro" -v "$(p scripts/go_oracle):/oracle:ro" -v "$(p .check/go_bin):/out" \
    -v silo-gomod:/go/pkg/mod -v silo-gocache:/root/.cache/go-build -e CGO_ENABLED=0 -e GOOS=linux -e GOARCH=amd64 \
    -e GOFLAGS=-buildvcs=false -w /src "$@"
}

# ---- 1. build ------------------------------------------------------------------------------------------------------
if [ ! -f .check/go_bin/silo-go ] || [ "${REBUILD:-0}" = 1 ]; then
  echo "== building silo-go with $GOIMG"
  gorun "$GOIMG" sh -c 'go version && go build -trimpath -o /out/silo-go . && go build -trimpath -overlay /oracle/go/overlay.json -o /out/oracle-admin ./cmd/oracleadmin'
fi
[ -f .check/go_bin/oracle-admin ] || gorun "$GOIMG" go build -trimpath -overlay /oracle/go/overlay.json -o /out/oracle-admin ./cmd/oracleadmin
{ echo "go-src go.mod sha256: $(sha256sum go-src/go.mod | cut -d' ' -f1)"; echo "go-src go.sum sha256: $(sha256sum go-src/go.sum | cut -d' ' -f1)";
  echo "silo-go sha256: $(sha256sum .check/go_bin/silo-go | cut -d' ' -f1)"; echo "toolchain image: $GOIMG";
  docker run --rm -v "$(p .check/go_bin):/b" alpine /b/silo-go --version 2>&1 | head -3; } > .check/go_bin/BUILD_INFO.txt

# ---- 2. byte vectors (go test through -overlay, go-src untouched) ----------------------------------------------------
if [ "${SKIP_VECTORS:-0}" != 1 ]; then
echo "== dumping Go msgp vectors"
gorun -e ORACLE_VECTORS_OUT=/out/vectors.json "$GOIMG" go test -overlay /oracle/go/overlay.json -count=1 -run TestOracleDumpVectors ./cmd/
cp .check/go_bin/vectors.json "$FIX/go_vectors.json"
fi

# XML / JSON byte vectors for tests/golden_xml.rs (bucket configs stored in .minio.sys, S3 responses; DOS-83)
if [ "${SKIP_XML_VECTORS:-0}" != 1 ]; then
echo "== dumping Go XML vectors"
gorun -e ORACLE_XML_OUT=/out/go_xml.json "$GOIMG" go test -overlay /oracle/go/overlay.json -count=1 -run TestOracleDumpXML ./cmd/
mkdir -p tests/fixtures/go_xml
cp .check/go_bin/go_xml.json tests/fixtures/go_xml/go_xml.json
fi

# ---- 3. python client image + TLS certificate -------------------------------------------------------------------------
docker image inspect s3lite-oracle-py >/dev/null 2>&1 || docker build -q -t s3lite-oracle-py -f - . < scripts/go_oracle/Dockerfile
docker volume inspect s3lite-oracle-certs >/dev/null 2>&1 || {
  docker volume create s3lite-oracle-certs >/dev/null
  docker run --rm -v s3lite-oracle-certs:/certs alpine sh -c 'apk add -q openssl >/dev/null && cd /certs &&
    printf "[req]\ndistinguished_name=dn\nx509_extensions=v3\nprompt=no\n[dn]\nCN=localhost\n[v3]\nsubjectAltName=DNS:localhost,DNS:host.docker.internal,DNS:silo-go-single,DNS:silo-go-four,DNS:silo-go-fourbig,DNS:s3lite-rust-single,DNS:s3lite-rust-four,DNS:s3lite-rust-fourbig,DNS:s3lite-rust,IP:127.0.0.1\n" > c.cnf &&
    openssl req -x509 -newkey rsa:2048 -nodes -days 3650 -keyout private.key -out public.crt -config c.cnf 2>/dev/null && chmod 644 private.key public.crt'
}
py() { docker run --rm -i --network $NET -v "$(p scripts/go_oracle):/py:ro" -v "$(p .check/golden_go):/out" -w /py s3lite-oracle-py python "$@"; }

wait_ready() { # wait_ready <name>
  py - <<PYEOF
import time, urllib3, requests, sys
urllib3.disable_warnings()
for _ in range(120):
    try:
        if requests.get("https://$1:9000/minio/health/ready", verify=False, timeout=2).status_code == 200:
            sys.exit(0)
    except Exception:
        pass
    time.sleep(1)
sys.exit("server $1 not ready")
PYEOF
}

# ---- 4. scenarios --------------------------------------------------------------------------------------------------------
i=0
for scn in $SCENARIOS; do
  i=$((i+1)); port=$((PORT_BASE+i)); name="silo-go-$scn"; vol="s3lite-oracle-go-$scn"
  echo "== scenario $scn (container $name, host port $port)"
  docker rm -f "$name" >/dev/null 2>&1 || true
  docker volume rm -f "$vol" >/dev/null
  docker volume create "$vol" >/dev/null
  if [ "$scn" = single ]; then drives='/data'; else drives='/data/d{1...4}'; fi
  docker run -d --name "$name" --network $NET -p "$port:9000" -v "$vol:/data" -v s3lite-oracle-certs:/certs:ro \
    -v "$(p .check/go_bin):/bin/gobin:ro" -e MINIO_ROOT_USER=oracleroot -e MINIO_ROOT_PASSWORD=oraclerootsecret \
    -e MINIO_KMS_SECRET_KEY="$KMSKEY" -e MINIO_CI_CD=1 alpine /bin/gobin/silo-go server "$drives" --address :9000 \
    --console-address :9001 --certs-dir /certs >/dev/null
  wait_ready "$name"
  EP="https://$name:9000"
  extra=""; [ "$scn" = fourbig ] && extra="--big"
  py gen_data.py "$EP" $extra
  docker run --rm --network $NET -v "$(p .check/go_bin):/b:ro" alpine /b/oracle-admin "$EP" oracleroot oraclerootsecret
  # let the scanner finish a cycle that has seen the data so data-usage / .usage.json are in the export
  for _ in $(seq 1 90); do
    docker exec "$name" sh -c 'ls /data/.minio.sys/buckets/.usage.json/xl.meta /data/d1/.minio.sys/buckets/.usage.json/xl.meta 2>/dev/null' | grep -q xl.meta && { n=found; break; }
    sleep 2
  done
  echo "scanner usage file: ${n:-none}"
  py manifest.py "$EP" "/out/$scn.manifest.json"
  docker run --rm --network $NET -v "$(p .check/go_bin):/b:ro" alpine /b/oracle-admin "$EP" oracleroot oraclerootsecret dump > "$OUT/$scn.admin.json"
  docker stop -t 120 "$name" >/dev/null
  code=$(docker inspect -f '{{.State.ExitCode}}' "$name"); echo "clean stop exit code: $code"
  docker logs "$name" > "$OUT/$scn.server.log" 2>&1 || true
  docker rm "$name" >/dev/null
  rm -rf "${OUT:?}/$scn" "$OUT/$scn.tar"; mkdir -p "$OUT/$scn"
  docker run --rm -v "$vol:/data:ro" alpine tar -C /data -cf - . > "$OUT/$scn.tar"
  tar -xf "$OUT/$scn.tar" -C "$OUT/$scn" 2>"$OUT/$scn.untar.err" || echo "  (host extraction had errors, see $OUT/$scn.untar.err; the .tar is authoritative)"
  case "$scn" in
    fourbig) ;;
    *)
      docker run --rm -v "$vol:/data:ro" alpine tar -C /data --exclude='*.minio.sys/tmp/*' -czf - . > "$FIX/$scn.tar.gz"
      cp "$OUT/$scn.manifest.json" "$FIX/$scn.manifest.json"; cp "$OUT/$scn.admin.json" "$FIX/$scn.admin.json"
      ls -l "$FIX/$scn.tar.gz" ;;
  esac
done
echo "== done; fixtures:"; du -ch "$FIX"/* | tail -1
