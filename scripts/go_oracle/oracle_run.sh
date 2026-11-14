#!/usr/bin/env bash
# Cross-read / cross-write runs between the Go reference and the Rust port (DOS-83).
#   oracle_run.sh go-on-go   <scn>   restart Go on its own export: manifest must equal the one taken before the stop
#   oracle_run.sh rust-on-go <scn>   Rust binary on a copy of the Go data directories; compare manifest with the Go one
#   oracle_run.sh rust-gen   <scn>   Rust binary on empty drives: gen_data.py + admin + manifest, clean stop, export
#   oracle_run.sh go-on-rust <scn>   Go binary on the export of rust-gen; compare with the manifest Rust produced
# Needs .check/golden_go/<scn>.tar (scripts/gen_go_oracle.sh) and the Rust binary in volume silo-target-oracle
# (SILO_TARGET_VOL=silo-target-oracle scripts/dk.sh cargo build). Results go to .check/oracle_out/.
set -uo pipefail
cd "$(dirname "$0")/../.."
export MSYS_NO_PATHCONV=1
SRC="$PWD"
if command -v cygpath >/dev/null 2>&1; then SRC="$(cygpath -w "$PWD")"; SEP='\'; else SEP='/'; fi
p() { echo "${SRC}${SEP}${1//\//$SEP}"; }
MODE="$1"; SCN="$2"
NET=s3lite-oracle-net
OUT=.check/oracle_out; mkdir -p "$OUT" .check/rust_gen
KMSKEY="oracle-key:MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY="
RUST_BIN="${RUST_BIN:-/cargo-target/s3lite-oracle-snapshot}"
BOOT_TIMEOUT="${BOOT_TIMEOUT:-120}"

py() { docker run --rm -i --network $NET -v "$(p scripts/go_oracle):/py:ro" -v "$(p .check):/chk" -w /py s3lite-oracle-py python "$@"; }

wait_ready() { # wait_ready <name> <timeout>: stops early when the server container has exited (fatal start error)
  local i
  for ((i = 0; i < $2; i++)); do
    [ "$(docker inspect -f '{{.State.Running}}' "$1" 2>/dev/null)" = true ] || { echo "server $1 not running"; return 1; }
    if py - >/dev/null 2>&1 <<PYEOF
import urllib3, requests, sys
urllib3.disable_warnings()
try:
    sys.exit(0 if requests.get("https://$1:9000/minio/health/ready", verify=False, timeout=2).status_code == 200 else 1)
except Exception:
    sys.exit(1)
PYEOF
    then return 0; fi
    sleep 1
  done
  echo "server $1 not ready"; return 1
}

start() { # start <go|rust> <name> <vol>
  local kind="$1" name="$2" vol="$3" drives
  if [[ "$SCN" == single* ]]; then drives='/data'; else drives='/data/d{1...4}'; fi
  docker rm -f "$name" >/dev/null 2>&1
  if [ "$kind" = go ]; then
    docker run -d --name "$name" --network $NET -v "$vol:/data" -v s3lite-oracle-certs:/certs:ro -v "$(p .check/go_bin):/bin/gobin:ro" \
      -e MINIO_ROOT_USER=oracleroot -e MINIO_ROOT_PASSWORD=oraclerootsecret -e MINIO_KMS_SECRET_KEY="$KMSKEY" -e MINIO_CI_CD=1 \
      alpine /bin/gobin/silo-go server "$drives" --address :9000 --console-address :9001 --certs-dir /certs >/dev/null
  else
    docker run -d --name "$name" --network $NET -v "$vol:/data" -v s3lite-oracle-certs:/certs:ro -v "${TARGET_VOL:-silo-target-oracle}:/cargo-target:ro" \
      -e MINIO_ROOT_USER=oracleroot -e MINIO_ROOT_PASSWORD=oraclerootsecret -e MINIO_KMS_SECRET_KEY="$KMSKEY" -e MINIO_CI_CD=1 \
      -e RUST_BACKTRACE=1 silo-dev "$RUST_BIN" server "$drives" --address :9000 --console-address :9001 --certs-dir /certs >/dev/null
  fi
  if ! wait_ready "$name" "$BOOT_TIMEOUT"; then
    echo "!! $name did not become ready; last log lines:"; docker logs --tail 40 "$name" 2>&1; return 1
  fi
}

stop() { # stop <name> <label>
  docker stop -t 120 "$1" >/dev/null; echo "$2 clean stop exit code: $(docker inspect -f '{{.State.ExitCode}}' "$1")"
  docker logs "$1" > "$OUT/$2.server.log" 2>&1; docker rm "$1" >/dev/null
}

load_tar() { # load_tar <tar> <vol>
  docker volume rm -f "$2" >/dev/null; docker volume create "$2" >/dev/null
  docker run --rm -i -v "$2:/data" alpine tar -xf - -C /data < "$1"
}

export_vol() { docker run --rm -v "$1:/data:ro" alpine tar -C /data -cf - . > "$2"; }
cmp_manifests() { py -X utf8 compare_manifests.py "/chk/$1" "/chk/$2" | tee "$OUT/$3.diff.txt" | tail -${4:-60}; echo "(full diff: $OUT/$3.diff.txt)"; }
admin() { docker run --rm --network $NET -v "$(p .check/go_bin):/b:ro" alpine /b/${ADMIN_BIN:-oracle-admin} "https://$1:9000" oracleroot oraclerootsecret "${@:2}"; }

case "$MODE" in
go-on-go)
  vol=s3lite-oracle-x-goongo-$SCN; load_tar ".check/golden_go/$SCN.tar" $vol
  start go silo-go-$SCN $vol || exit 1
  py manifest.py https://silo-go-$SCN:9000 /chk/oracle_out/goongo_$SCN.manifest.json
  stop silo-go-$SCN goongo_$SCN
  cmp_manifests golden_go/$SCN.manifest.json oracle_out/goongo_$SCN.manifest.json goongo_$SCN ;;
legacy-prep)  # builds .check/golden_go/<scn>.tar (4 drives, objects of "plain" and "sse" in the xl.json layout) from the Go export of "four"
  # scn: legacy (format V3 + CRCMOD), legacyv2 (format.json V2), legacyv1 (format.json V1, jbod). V1/V2 lose the deployment id on
  # migration (see report), so the Go reference run on them is expected to refuse to start; only legacy has a Go manifest.
  if [ "$SCN" = singlefs ]; then  # pre-xl "fs" backend volume (single drive, format.json {"format":"fs"}): both servers must refuse it
    vol=s3lite-oracle-x-legacyprep; load_tar ".check/golden_go/single.tar" $vol
    docker run --rm -v "$vol:/data" alpine sh -c 'echo "{\"version\":\"1\",\"format\":\"fs\",\"id\":\"6f1c5d1e-8c1b-4d3a-9a55-0d4f3a0b6a11\",\"fs\":{\"version\":\"2\"}}" > /data/.minio.sys/format.json; mkdir -p /data/.minio.sys/multipart /data/.minio.sys/buckets/plain; cat /data/.minio.sys/format.json'
    export_vol $vol ".check/golden_go/singlefs.tar"; exit 0
  fi
  case "$SCN" in legacy|legacycfg|legacyiam|legacyconfig) fv=3;; legacyv2) fv=2;; legacyv1) fv=1;; *) echo "legacy-prep needs scenario legacy|legacycfg|legacyv2|legacyv1"; exit 2;; esac
  vol=s3lite-oracle-x-legacyprep; load_tar ".check/golden_go/four.tar" $vol
  gotest() { # gotest <TestName> <ENV=val>...
    local t="$1"; shift; local envs=()
    for e in "$@"; do envs+=(-e "$e"); done
    docker run --rm -v "$(p go-src):/src:ro" -v "$(p scripts/go_oracle):/oracle:ro" -v "$vol:/dd"       -v silo-gomod:/go/pkg/mod -v silo-gocache:/root/.cache/go-build -e CGO_ENABLED=0 -e GOFLAGS=-buildvcs=false       -e ORACLE_DATA_DIR=/dd "${envs[@]}" -w /src golang:1.27.4       go test -overlay /oracle/go/overlay.json -count=1 -v -run "$t" ./cmd/ 2>&1 | tail -8
  }
  gotest TestOracleMakeLegacy ORACLE_LEGACY_BUCKETS=plain,sse
  if [ "$SCN" = legacycfg ]; then
    # bucket level config files of releases before 2020-05 (policy.json ... instead of .metadata.bin), see zz_oracle_legacycfg_test.go
    gotest TestOracleLegacyConfigs
    gotest TestOracleMakeLegacy ORACLE_LEGACY_BUCKETS=.minio.sys/buckets       ORACLE_LEGACY_ONLY=policy.json,tagging.xml,quota.json,lifecycle.xml,bucket-encryption.xml,object-lock.xml,object-lock-enabled.json,notification.xml
  fi
  if [ "$SCN" = legacyiam ] || [ "$SCN" = legacyconfig ]; then
    # IAM users/groups/policies (plain and madmin-encrypted) resp. a pre-KV config.json; the whole config tree becomes xl.json
    gotest TestOracleLegacySys ORACLE_SYS_SET=${SCN#legacy} ORACLE_CFG_VERSION=${CFG_VERSION:-33}
    gotest TestOracleMakeLegacy ORACLE_LEGACY_BUCKETS=.minio.sys/config
  fi
  docker run --rm -v "$vol:/data" -v "$(p scripts/go_oracle):/py:ro" -w /py s3lite-oracle-py python make_legacy.py /data $fv
  export_vol $vol ".check/golden_go/$SCN.tar"
  if [ "$fv" = 3 ]; then
    load_tar ".check/golden_go/$SCN.tar" s3lite-oracle-x-legacygo
    start go silo-go-$SCN s3lite-oracle-x-legacygo || exit 1
    py manifest.py https://silo-go-$SCN:9000 /chk/golden_go/$SCN.manifest.json
    admin silo-go-$SCN dump > ".check/golden_go/$SCN.admin.json" 2>&1
    admin silo-go-$SCN heal > ".check/golden_go/$SCN.heal.txt" 2>&1
    ADMIN_BIN=oracle-admin-lg admin silo-go-$SCN cfg > ".check/golden_go/$SCN.cfg.json" 2>&1
    py legacy_iam_check.py https://silo-go-$SCN:9000 /chk/golden_go/$SCN.iam.json 2>&1 | tail -1
    stop silo-go-$SCN golden_$SCN
    export_vol s3lite-oracle-x-legacygo ".check/golden_go/$SCN.after_go.tar"  # what the Go server leaves behind (migrated configs, ...)
    cmp_manifests golden_go/four.manifest.json golden_go/$SCN.manifest.json golden_four_vs_$SCN
  fi ;;
legacy-ops)  # legacy-ops <go|rust>: mutate the xl.json volume ($TAR, default legacy) through the S3 API with one of the servers, heal, export
  # TAMPER="sh command run on /data before the start" (e.g. remove one drive's copy of an object).
  kind="$SCN"; tar_="${TAR:-legacy}"; vol=s3lite-oracle-x-lops-$kind; load_tar ".check/golden_go/$tar_.tar" $vol
  [ -n "${TAMPER:-}" ] && docker run --rm -v "$vol:/data" alpine sh -c "$TAMPER"
  start "$kind" s3lite-$kind-lops $vol || exit 1
  py ${OPS_SCRIPT:-legacy_ops.py} https://s3lite-$kind-lops:9000 /chk/oracle_out/lops_$kind.ops.json 2>&1 | tail -3
  if [ -n "${OPS_ONLY:-}" ]; then stop s3lite-$kind-lops lops_$kind; export_vol $vol ".check/rust_gen/lops_$kind.tar"; exit 0; fi   # quick probe: no manifest / heal / export
  py manifest.py https://s3lite-$kind-lops:9000 /chk/oracle_out/lops_$kind.manifest.json
  admin s3lite-$kind-lops heal > "$OUT/lops_$kind.heal.txt" 2>&1
  py manifest.py https://s3lite-$kind-lops:9000 /chk/oracle_out/lops_$kind.afterheal.manifest.json
  stop s3lite-$kind-lops lops_$kind
  echo "panics in $kind server log: $(grep -c "panicked" "$OUT/lops_$kind.server.log")"
  export_vol $vol ".check/rust_gen/lops_$kind.tar"
  for d in d1 d2 d3 d4; do
    docker run --rm -v "$vol:/data:ro" alpine sh -c "cd /data/$d && find . -path ./.minio.sys -prune -o -type f -print | sed -E 's#/[0-9a-f]{8}-[0-9a-f-]{27}/#/<dd>/#' | sort" > "$OUT/lops_$kind.layout_$d.txt"
  done
  grep -h "heal item detail\|summary\|items" "$OUT/lops_$kind.heal.txt" | head -12 ;;
legacy-cross)  # legacy-cross <go|rust>: that server on the export of the OTHER server's legacy-ops run (rollback / cross-read check)
  kind="$SCN"; other=rust; [ "$kind" = rust ] && other=go
  vol=s3lite-oracle-x-lcross-$kind; load_tar ".check/rust_gen/lops_$other.tar" $vol
  start "$kind" s3lite-$kind-lcross $vol || exit 1
  py manifest.py https://s3lite-$kind-lcross:9000 /chk/oracle_out/lcross_${kind}_on_$other.manifest.json
  stop s3lite-$kind-lcross lcross_${kind}_on_$other
  echo "--- $kind reading the volume written by $other: vs the manifest $other took after its own ops"
  cmp_manifests oracle_out/lops_$other.afterheal.manifest.json oracle_out/lcross_${kind}_on_$other.manifest.json lcross_${kind}_on_$other ;;
fmt-probe)  # fmt-probe <scn>: does Go / Rust start on .check/golden_go/<scn>.tar? what is format.json afterwards? (V1/V2 migration, deployment id)
  for kind in go rust; do
    vol=s3lite-oracle-x-fmt-$kind; load_tar ".check/golden_go/$SCN.tar" $vol
    echo "=== $kind: format.json before"; docker run --rm -v "$vol:/data:ro" alpine cat /data/d1/.minio.sys/format.json; echo
    if BOOT_TIMEOUT="${BOOT_TIMEOUT:-40}" start "$kind" s3lite-$kind-fmt $vol; then
      echo "=== $kind: READY"
      py manifest.py https://s3lite-$kind-fmt:9000 /chk/oracle_out/fmt_${SCN}_$kind.manifest.json 2>&1 | tail -1
    fi
    docker logs s3lite-$kind-fmt 2>&1 | tail -${LOG_LINES:-12} | cut -c1-300
    docker stop -t 60 s3lite-$kind-fmt >/dev/null 2>&1; docker rm -f s3lite-$kind-fmt >/dev/null 2>&1
    echo "=== $kind: format.json after (d1, d4)"
    docker run --rm -v "$vol:/data:ro" alpine sh -c "cat /data/d1/.minio.sys/format.json; echo; cat /data/d4/.minio.sys/format.json; echo; ls /data/d1/.minio.sys /data/d1/.minio.sys/tmp/.trash 2>&1 | head -20"
  done ;;
rust-on-go)
  vol=s3lite-oracle-x-rustongo-$SCN; load_tar ".check/golden_go/$SCN.tar" $vol
  start rust s3lite-rust-$SCN $vol || exit 1
  py manifest.py https://s3lite-rust-$SCN:9000 /chk/oracle_out/rustongo_$SCN.manifest.json
  admin s3lite-rust-$SCN dump > "$OUT/rustongo_$SCN.admin.json" 2> "$OUT/rustongo_$SCN.admin.err"
  admin s3lite-rust-$SCN heal > "$OUT/rustongo_$SCN.heal.txt" 2>&1
  if [ -f ".check/golden_go/$SCN.cfg.json" ]; then
    ADMIN_BIN=oracle-admin-lg admin s3lite-rust-$SCN cfg > "$OUT/rustongo_$SCN.cfg.json" 2>&1
    py legacy_iam_check.py https://s3lite-rust-$SCN:9000 /chk/oracle_out/rustongo_$SCN.iam.json 2>&1 | tail -1
  fi
  stop s3lite-rust-$SCN rustongo_$SCN
  echo "panics in Rust server log: $(grep -c "panicked" "$OUT/rustongo_$SCN.server.log")"
  export_vol $vol ".check/rust_gen/rustongo_$SCN.tar"
  echo "--- manifest diff (Go-side vs Rust-on-Go-data)"; cmp_manifests golden_go/$SCN.manifest.json oracle_out/rustongo_$SCN.manifest.json rustongo_$SCN
  echo "--- admin diff (Go-side vs Rust)"; py compare_admin.py /chk/golden_go/$SCN.admin.json /chk/oracle_out/rustongo_$SCN.admin.json | head -30
  echo "--- heal output"; head -20 "$OUT/rustongo_$SCN.heal.txt" ;;
rust-gen)
  vol=s3lite-oracle-x-rustgen-$SCN; docker volume rm -f $vol >/dev/null; docker volume create $vol >/dev/null
  start rust s3lite-rust-$SCN $vol || exit 1
  EP=https://s3lite-rust-$SCN:9000; extra=""; [ "$SCN" = fourbig ] && extra="--big"
  py gen_data.py $EP $extra 2>&1 | tail -15
  admin s3lite-rust-$SCN 2>&1 | tail -20
  py manifest.py $EP /chk/oracle_out/rustgen_$SCN.manifest.json
  admin s3lite-rust-$SCN dump > "$OUT/rustgen_$SCN.admin.json" 2> "$OUT/rustgen_$SCN.admin.err"
  stop s3lite-rust-$SCN rustgen_$SCN
  export_vol $vol ".check/rust_gen/$SCN.tar" ;;
go-on-rust)
  vol=s3lite-oracle-x-goonrust-$SCN; load_tar ".check/rust_gen/$SCN.tar" $vol
  start go silo-go-$SCN $vol || exit 1
  py manifest.py https://silo-go-$SCN:9000 /chk/oracle_out/goonrust_$SCN.manifest.json
  admin silo-go-$SCN dump > "$OUT/goonrust_$SCN.admin.json" 2> "$OUT/goonrust_$SCN.admin.err"
  stop silo-go-$SCN goonrust_$SCN
  echo "go server errors: $(grep -c "Error:\|panic" "$OUT/goonrust_$SCN.server.log")"
  echo "--- manifest diff (Rust-written vs Go reading it)"; cmp_manifests oracle_out/rustgen_$SCN.manifest.json oracle_out/goonrust_$SCN.manifest.json goonrust_$SCN
  echo "--- admin diff (Rust-written vs Go reading it)"; py compare_admin.py /chk/oracle_out/rustgen_$SCN.admin.json /chk/oracle_out/goonrust_$SCN.admin.json | head -30 ;;
*) echo "unknown mode $MODE"; exit 2 ;;
esac
