#!/usr/bin/env bash
# Regenerates the Go-produced .minio.sys fixtures for the DOS-83 volume-switch tests.
#   scripts/gen_go_iam.sh            build the Go driver, create crypto vectors and two real volumes
#   scripts/gen_go_iam.sh verify DIR ENDPOINT   check a running server against DIR/manifest.json
# Needs Docker, the silo-gomod volume (module cache of go-src) and a Go server binary at
# .check/go_bin/silo-go (built from go-src). Output: tests/fixtures/go_iam/.
set -euo pipefail
cd "$(dirname "$0")/.."
export MSYS_NO_PATHCONV=1
W() { if command -v cygpath >/dev/null 2>&1; then cygpath -w "$1"; else echo "$1"; fi; }
ROOT="$PWD"
OUT="$ROOT/tests/fixtures/go_iam"
SCR="$ROOT/.check/iam"
GOIMG=golang:1.27.4
mkdir -p "$OUT" "$SCR/out"
cat > "$SCR/ov.json" <<JSON
{"Replace":{"/src/zz/iamgen/main.go":"/gen/main.go","/src/zz/iamgen/crypto.go":"/gen/crypto.go"}}
JSON
GODOCK=(docker run --rm -v silo-gomod:/go/pkg/mod -v silo-gocache:/root/.cache/go-build
  -v "$(W "$ROOT/go-src"):/src:ro" -v "$(W "$ROOT/tests/fixtures/go_iam/gen"):/gen:ro"
  -v "$(W "$SCR/ov.json"):/ov.json:ro" -v "$(W "$SCR/out"):/out" -v "$(W "$ROOT/.check/go_bin"):/gobin:ro"
  -e GOFLAGS=-mod=mod -e GOPROXY=off)

build_driver() {
  "${GODOCK[@]}" "$GOIMG" sh -c 'cd /src && go build -overlay /ov.json -o /out/iamgen ./zz/iamgen'
}

# create_volume NAME KMS(0|1): runs the real Go server on 4 drives, drives it with the Go client,
# stops it and packs the drives (+ manifest) into tests/fixtures/go_iam/NAME.tgz
create_volume() {
  local name="$1" kms="$2" setupcmd="${3:-setup}"
  rm -rf "$SCR/out/$name"; mkdir -p "$SCR/out/$name"
  local kmsenv=""
  if [ "$kms" = "1" ]; then kmsenv='export MINIO_KMS_SECRET_KEY=iam-test-key:AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=;'; fi
  "${GODOCK[@]}" "$GOIMG" bash -c "
    set -eo pipefail
    $kmsenv
    export MINIO_ROOT_USER=rootuser MINIO_ROOT_PASSWORD=rootsecret123 MINIO_CI_CD=1
    mkdir -p /vol/d1 /vol/d2 /vol/d3 /vol/d4 /certs/CAs /tmp/cg
    (cd /tmp/cg && go run /usr/local/go/src/crypto/tls/generate_cert.go --host 127.0.0.1,localhost --ecdsa-curve P256 --duration 87600h >/dev/null)
    cp /tmp/cg/cert.pem /certs/public.crt; cp /tmp/cg/key.pem /certs/private.key; cp /tmp/cg/cert.pem /certs/CAs/public.crt
    mkdir -p /out/certs && cp /certs/public.crt /certs/private.key /out/certs/
    /gobin/silo-go server /vol/d{1...4} --certs-dir /certs --address 127.0.0.1:9000 --console-address 127.0.0.1:9001 >/out/$name/server.log 2>&1 &
    pid=\$!
    mkdir -p /vol/t1
    /gobin/silo-go server /vol/t1 --certs-dir /certs --address 127.0.0.1:9100 --console-address 127.0.0.1:9101 >/out/$name/tier_server.log 2>&1 &
    tpid=\$!
    for i in \$(seq 1 120); do wget -q --no-check-certificate -O- https://127.0.0.1:9000/minio/health/ready >/dev/null 2>&1 && wget -q --no-check-certificate -O- https://127.0.0.1:9100/minio/health/ready >/dev/null 2>&1 && break; sleep 1; done
    /out/iamgen $setupcmd https://127.0.0.1:9000 rootuser rootsecret123 $kms /out/$name/manifest.json https://127.0.0.1:9100 2>&1 | tee /out/$name/setup.log
    /out/iamgen verify https://127.0.0.1:9000 /out/$name/manifest.json > /out/$name/verify_go.txt || true
    sleep 2
    kill -TERM \$pid \$tpid; wait \$pid \$tpid || true
    cd /vol && tar czf /out/$name/volume.tgz --exclude='*/.minio.sys/tmp/*' d1 d2 d3 d4
  "
  cp "$SCR/out/$name/manifest.json" "$OUT/$name.manifest.json"
  cp "$SCR/out/$name/volume.tgz" "$OUT/$name.tgz"
  echo "== $name: Go self-verification"; tail -5 "$SCR/out/$name/verify_go.txt"
}

# serve_rust NAME: mounts a copy of the Go-created volume NAME under the Rust binary (no conversion step),
# drives it with the Go client in verify mode and then lets the Go server open the (Rust-touched) volume
# again (rollback). Needs the Rust binary: SILO_TARGET_VOL=silo-target-iam scripts/dk.sh cargo build --bin s3lite
serve_rust() {
  local name="$1" kms="$2"
  local kmsenv=""
  if [ "$kms" = "1" ]; then kmsenv='export MINIO_KMS_SECRET_KEY=iam-test-key:AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=;'; fi
  mkdir -p "$SCR/rust_$name"
  docker run --rm -v "${SILO_TARGET_VOL:-silo-target-iam}:/cargo-target:ro" -v "$(W "$OUT"):/fx:ro" -v "$(W "$SCR/out"):/out"     -v "$(W "$SCR/rust_$name"):/res" -v "$(W "$ROOT/.check/go_bin"):/gobin:ro" silo-dev bash -c "
    set -eo pipefail
    $kmsenv
    export MINIO_ROOT_USER=rootuser MINIO_ROOT_PASSWORD=rootsecret123 MINIO_CI_CD=1
    rm -rf /vol && mkdir -p /vol /certs/CAs && tar xzf /fx/$name.tgz -C /vol
    cp /out/certs/* /certs/ && cp /out/certs/public.crt /certs/CAs/public.crt
    /cargo-target/debug/s3lite server /vol/d{1...4} --certs-dir /certs --address 127.0.0.1:9000 --console-address 127.0.0.1:9001 >/res/rust_server.log 2>&1 &
    pid=\$!
    for i in \$(seq 1 120); do curl -sk https://127.0.0.1:9000/minio/health/ready >/dev/null && break; sleep 1; done
    /out/iamgen verify https://127.0.0.1:9000 /fx/$name.manifest.json 2>&1 | tee /res/verify_rust.txt || true
    kill -TERM \$pid; wait \$pid || true
    (cd /vol && tar czf /res/after_rust.tgz d1 d2 d3 d4)
    echo '--- rollback: Go server on the volume the Rust server just used'
    /gobin/silo-go server /vol/d{1...4} --certs-dir /certs --address 127.0.0.1:9000 --console-address 127.0.0.1:9001 >/res/go_after_rust.log 2>&1 &
    gpid=\$!
    for i in \$(seq 1 120); do curl -sk https://127.0.0.1:9000/minio/health/ready >/dev/null && break; sleep 1; done
    /out/iamgen verify https://127.0.0.1:9000 /fx/$name.manifest.json 2>&1 | tee /res/verify_go_after_rust.txt || true
    kill -TERM \$gpid; wait \$gpid || true
  "
}

# rollback_cycle NAME: the DOS-83 volume-switch cycle on a copy of the Go-created volume NAME:
#   Go sets api stale_uploads_expiry=48h -> Rust must show it (persisted config applied at start),
#   Rust creates a user, a service account under that user and STS credentials -> Go must accept them
#   (zero time written as year 1, not 1970), Rust restarts and still sees everything, all 11 built-in
#   canned policies exist. Needs the Rust binary in $SILO_TARGET_VOL.
rollback_cycle() {
  local name="$1" kmsenv=""
  [ "$name" = vol_kms ] && kmsenv="iam-test-key:AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8="
  mkdir -p "$SCR/rb_$name"
  cat > "$SCR/rb_inner.sh" <<'INNER'
set -o pipefail
export MINIO_ROOT_USER=rootuser MINIO_ROOT_PASSWORD=rootsecret123 MINIO_CI_CD=1
[ -n "$KMSKEY" ] && export MINIO_KMS_SECRET_KEY="$KMSKEY"
mkdir -p /vol /certs/CAs && tar xzf /fx/$NAME.tgz -C /vol
cp /out/certs/* /certs/ && cp /out/certs/public.crt /certs/CAs/public.crt
EP=https://127.0.0.1:9000
G=/gobin/silo-go; R=/cargo-target/debug/s3lite; I=/out/iamgen
run() { # run BIN TAG CMD...: start the server, run the command, stop the server
  local bin=$1 tag=$2; shift 2
  $bin server /vol/d{1...4} --certs-dir /certs --address 127.0.0.1:9000 --console-address 127.0.0.1:9001 >/res/$tag.log 2>&1 &
  local pid=$!
  for i in $(seq 1 120); do curl -sk $EP/minio/health/ready >/dev/null && break; sleep 1; done
  echo "--- $tag" | tee -a /res/results.txt
  "$@" 2>&1 | tee -a /res/results.txt
  kill -TERM $pid; wait $pid || true
}
: > /res/results.txt
run $G go1 $I cfgset $EP rootuser rootsecret123 'api stale_uploads_expiry=48h'
run $R rust1 sh -c "$I cfgget $EP rootuser rootsecret123 api stale_uploads_expiry 48h; $I rbsetup $EP rootuser rootsecret123 /res/sts.json; $I rbverify $EP rootuser rootsecret123 /res/sts.json"
run $G go2 sh -c "$I cfgget $EP rootuser rootsecret123 api stale_uploads_expiry 48h; $I rbverify $EP rootuser rootsecret123 /res/sts.json"
run $R rust2 sh -c "$I cfgget $EP rootuser rootsecret123 api stale_uploads_expiry 48h; $I rbverify $EP rootuser rootsecret123 /res/sts.json"
INNER
  docker run --rm -e NAME="$name" -e KMSKEY="$kmsenv" -v "${SILO_TARGET_VOL:-silo-target-iam}:/cargo-target:ro" -v "$(W "$OUT"):/fx:ro" -v "$(W "$SCR/out"):/out"     -v "$(W "$SCR/rb_$name"):/res" -v "$(W "$ROOT/.check/go_bin"):/gobin:ro" -v "$(W "$SCR/rb_inner.sh"):/inner.sh:ro" silo-dev bash /inner.sh
  grep -c FAIL "$SCR/rb_$name/results.txt" || true
}

case "${1:-all}" in
  verify)
    # scripts/gen_go_iam.sh verify NAME ENDPOINT (endpoint reachable from a docker container, e.g. http://host.docker.internal:9000)
    build_driver
    "${GODOCK[@]}" "$GOIMG" /out/iamgen verify "$3" "/gen/../../../../../tests/fixtures/go_iam/$2.manifest.json" 2>/dev/null || \
    docker run --rm -v "$(W "$SCR/out"):/out" -v "$(W "$OUT"):/fx:ro" "$GOIMG" /out/iamgen verify "$3" "/fx/$2.manifest.json"
    ;;
  crypto)
    build_driver
    "${GODOCK[@]}" "$GOIMG" /out/iamgen crypto /out
    cp "$SCR/out/crypto_vectors.json" "$OUT/crypto_vectors.json"
    ;;
  checkcrypto)
    # scripts/gen_go_iam.sh checkcrypto DIR (DIR holds rust_out.json written by tests/golden_iam_crypto.rs)
    build_driver
    cp "$OUT/crypto_vectors.json" "$2/crypto_vectors.json" 2>/dev/null || true
    docker run --rm -v "$(W "$SCR/out"):/out" -v "$(W "$2"):/chk" "$GOIMG" sh -c 'cp /chk/*.json /chk/ 2>/dev/null; /out/iamgen checkcrypto /chk'
    ;;
  legacy)
    # volume with legacy .minio.sys layouts (see tests/fixtures/go_iam/gen/legacy_gen_test.go)
    cat > "$SCR/ov_legacy.json" <<JSON
{"Replace":{"/src/cmd/zz_legacy_gen_test.go":"/gen/legacy_gen_test.go"}}
JSON
    rm -rf "$SCR/out/vol_legacy"; mkdir -p "$SCR/out/vol_legacy"
    "${GODOCK[@]}" -v "$(W "$SCR/ov_legacy.json"):/ov_legacy.json:ro" -e ZZ_OUT=/out/vol_legacy "$GOIMG" sh -c 'cd /src && go test -overlay /ov_legacy.json -run TestZZGenLegacy -count=1 ./cmd && cd /out/vol_legacy && tar czf ../vol_legacy.tgz d1 d2 d3 d4'
    cp "$SCR/out/vol_legacy.tgz" "$OUT/vol_legacy.tgz"
    ;;
  rb)
    # scripts/gen_go_iam.sh rb vol_plain|vol_kms
    build_driver
    rollback_cycle "$2"
    ;;
  go)
    # scripts/gen_go_iam.sh go NAME: baseline, the Go server restarts on its own volume and passes the checks
    build_driver
    name="$2"; kms=0; [ "$name" = vol_kms ] && kms=1
    mkdir -p "$SCR/go_$name"
    kmsenv=""; [ "$kms" = 1 ] && kmsenv='export MINIO_KMS_SECRET_KEY=iam-test-key:AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=;'
    docker run --rm -v "$(W "$OUT"):/fx:ro" -v "$(W "$SCR/out"):/out" -v "$(W "$SCR/go_$name"):/res" -v "$(W "$ROOT/.check/go_bin"):/gobin:ro" silo-dev bash -c "
      set -eo pipefail
      $kmsenv
      export MINIO_ROOT_USER=rootuser MINIO_ROOT_PASSWORD=rootsecret123 MINIO_CI_CD=1
      rm -rf /vol && mkdir -p /vol /certs/CAs && tar xzf /fx/$name.tgz -C /vol
      cp /out/certs/* /certs/ && cp /out/certs/public.crt /certs/CAs/public.crt
      /gobin/silo-go server /vol/d{1...4} --certs-dir /certs --address 127.0.0.1:9000 --console-address 127.0.0.1:9001 >/res/go_server.log 2>&1 &
      pid=\$!
      for i in \$(seq 1 120); do curl -sk https://127.0.0.1:9000/minio/health/ready >/dev/null && break; sleep 1; done
      /out/iamgen verify https://127.0.0.1:9000 /fx/$name.manifest.json 2>&1 | tee /res/verify_go_restart.txt || true
      kill -TERM \$pid; wait \$pid || true
    "
    ;;
  rust)
    # scripts/gen_go_iam.sh rust vol_plain|vol_kms|vol_legacy
    build_driver
    serve_rust "$2" "$([ "$2" = vol_kms ] && echo 1 || echo 0)"
    ;;
  all)
    build_driver
    "${GODOCK[@]}" "$GOIMG" /out/iamgen crypto /out
    cp "$SCR/out/crypto_vectors.json" "$OUT/crypto_vectors.json"
    create_volume vol_plain 0
    create_volume vol_kms 1
    create_volume vol_sr 0 setupsr
    ;;
  sr)
    build_driver
    create_volume vol_sr 0 setupsr
    ;;
esac
