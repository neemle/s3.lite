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
NET=silo-oracle-net
OUT=.check/oracle_out; mkdir -p "$OUT" .check/rust_gen
KMSKEY="oracle-key:MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY="
RUST_BIN="${RUST_BIN:-/cargo-target/silo-oracle-snapshot}"
BOOT_TIMEOUT="${BOOT_TIMEOUT:-120}"

py() { docker run --rm -i --network $NET -v "$(p scripts/go_oracle):/py:ro" -v "$(p .check):/chk" -w /py silo-oracle-py python "$@"; }

wait_ready() { # wait_ready <name> <timeout>
  py - <<PYEOF
import time, urllib3, requests, sys
urllib3.disable_warnings()
for _ in range($2):
    try:
        if requests.get("https://$1:9000/minio/health/ready", verify=False, timeout=2).status_code == 200:
            sys.exit(0)
    except Exception:
        pass
    time.sleep(1)
sys.exit("server $1 not ready")
PYEOF
}

start() { # start <go|rust> <name> <vol>
  local kind="$1" name="$2" vol="$3" drives
  if [ "$SCN" = single ]; then drives='/data'; else drives='/data/d{1...4}'; fi
  docker rm -f "$name" >/dev/null 2>&1
  if [ "$kind" = go ]; then
    docker run -d --name "$name" --network $NET -v "$vol:/data" -v silo-oracle-certs:/certs:ro -v "$(p .check/go_bin):/bin/gobin:ro" \
      -e MINIO_ROOT_USER=oracleroot -e MINIO_ROOT_PASSWORD=oraclerootsecret -e MINIO_KMS_SECRET_KEY="$KMSKEY" -e MINIO_CI_CD=1 \
      alpine /bin/gobin/silo-go server "$drives" --address :9000 --console-address :9001 --certs-dir /certs >/dev/null
  else
    docker run -d --name "$name" --network $NET -v "$vol:/data" -v silo-oracle-certs:/certs:ro -v silo-target-oracle:/cargo-target:ro \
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
admin() { docker run --rm --network $NET -v "$(p .check/go_bin):/b:ro" alpine /b/oracle-admin "https://$1:9000" oracleroot oraclerootsecret "${@:2}"; }

case "$MODE" in
go-on-go)
  vol=silo-oracle-x-goongo-$SCN; load_tar ".check/golden_go/$SCN.tar" $vol
  start go silo-go-$SCN $vol || exit 1
  py manifest.py https://silo-go-$SCN:9000 /chk/oracle_out/goongo_$SCN.manifest.json
  stop silo-go-$SCN goongo_$SCN
  cmp_manifests golden_go/$SCN.manifest.json oracle_out/goongo_$SCN.manifest.json goongo_$SCN ;;
legacy-prep)  # builds .check/golden_go/legacy.tar (4 drives, objects in the xl.json layout) from the Go export of "four"
  [ "$SCN" = legacy ] || { echo "legacy-prep needs scenario name 'legacy'"; exit 2; }
  vol=silo-oracle-x-legacyprep; load_tar ".check/golden_go/four.tar" $vol
  docker run --rm -v "$vol:/data" -v "$(p scripts/go_oracle):/py:ro" -v "$(p .check/golden_go):/g:ro" -w /py silo-oracle-py python make_legacy.py /data /g/four.manifest.json
  export_vol $vol ".check/golden_go/legacy.tar"
  load_tar ".check/golden_go/legacy.tar" silo-oracle-x-legacygo
  start go silo-go-legacy silo-oracle-x-legacygo || exit 1
  py manifest.py https://silo-go-legacy:9000 /chk/golden_go/legacy.manifest.json
  admin silo-go-legacy dump > ".check/golden_go/legacy.admin.json" 2>&1
  stop silo-go-legacy golden_legacy
  cmp_manifests golden_go/four.manifest.json golden_go/legacy.manifest.json golden_four_vs_legacy ;;
rust-on-go)
  vol=silo-oracle-x-rustongo-$SCN; load_tar ".check/golden_go/$SCN.tar" $vol
  start rust silo-rust-$SCN $vol || exit 1
  py manifest.py https://silo-rust-$SCN:9000 /chk/oracle_out/rustongo_$SCN.manifest.json
  admin silo-rust-$SCN dump > "$OUT/rustongo_$SCN.admin.json" 2> "$OUT/rustongo_$SCN.admin.err"
  admin silo-rust-$SCN heal > "$OUT/rustongo_$SCN.heal.txt" 2>&1
  stop silo-rust-$SCN rustongo_$SCN
  echo "panics in Rust server log: $(grep -c "panicked" "$OUT/rustongo_$SCN.server.log")"
  export_vol $vol ".check/rust_gen/rustongo_$SCN.tar"
  echo "--- manifest diff (Go-side vs Rust-on-Go-data)"; cmp_manifests golden_go/$SCN.manifest.json oracle_out/rustongo_$SCN.manifest.json rustongo_$SCN
  echo "--- admin diff (Go-side vs Rust)"; py compare_admin.py /chk/golden_go/$SCN.admin.json /chk/oracle_out/rustongo_$SCN.admin.json | head -30
  echo "--- heal output"; head -20 "$OUT/rustongo_$SCN.heal.txt" ;;
rust-gen)
  vol=silo-oracle-x-rustgen-$SCN; docker volume rm -f $vol >/dev/null; docker volume create $vol >/dev/null
  start rust silo-rust-$SCN $vol || exit 1
  EP=https://silo-rust-$SCN:9000; extra=""; [ "$SCN" = fourbig ] && extra="--big"
  py gen_data.py $EP $extra 2>&1 | tail -15
  admin silo-rust-$SCN 2>&1 | tail -20
  py manifest.py $EP /chk/oracle_out/rustgen_$SCN.manifest.json
  admin silo-rust-$SCN dump > "$OUT/rustgen_$SCN.admin.json" 2> "$OUT/rustgen_$SCN.admin.err"
  stop silo-rust-$SCN rustgen_$SCN
  export_vol $vol ".check/rust_gen/$SCN.tar" ;;
go-on-rust)
  vol=silo-oracle-x-goonrust-$SCN; load_tar ".check/rust_gen/$SCN.tar" $vol
  start go silo-go-$SCN $vol || exit 1
  py manifest.py https://silo-go-$SCN:9000 /chk/oracle_out/goonrust_$SCN.manifest.json
  admin silo-go-$SCN dump > "$OUT/goonrust_$SCN.admin.json" 2> "$OUT/goonrust_$SCN.admin.err"
  stop silo-go-$SCN goonrust_$SCN
  echo "go server errors: $(grep -c "Error:\|panic" "$OUT/goonrust_$SCN.server.log")"
  echo "--- manifest diff (Rust-written vs Go reading it)"; cmp_manifests oracle_out/rustgen_$SCN.manifest.json oracle_out/goonrust_$SCN.manifest.json goonrust_$SCN
  echo "--- admin diff (Rust-written vs Go reading it)"; py compare_admin.py /chk/oracle_out/rustgen_$SCN.admin.json /chk/oracle_out/goonrust_$SCN.admin.json | head -30 ;;
*) echo "unknown mode $MODE"; exit 2 ;;
esac
