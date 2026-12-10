#!/usr/bin/env bash
# XML fidelity cross runs (DOS-83): the same S3 XML probe (xml_probe.py) against the reference server and ours, raw bytes
# diffed, plus the rollback check "bucket metadata written by ours loads in the reference server".
#   xml_oracle.sh all            go-fresh, rust-fresh, go-on-rust, rust-on-go, then compare
#   xml_oracle.sh go-fresh       reference server on an empty drive: probe setup + read -> .check/xml_out/go.json, export go.tar
#   xml_oracle.sh rust-fresh     ours on an empty drive: same -> rust.json / rust.tar
#   xml_oracle.sh go-on-rust     reference server on rust.tar: probe read -> goonrust.json (every config API must answer 200)
#   xml_oracle.sh rust-on-go     ours on go.tar: probe read -> rustongo.json
#   xml_oracle.sh compare        xml_compare.py over the files above
# Needs: .check/go_bin/silo-go, our binary at $RUST_BIN inside volume silo-target-xml (SILO_TARGET_VOL=silo-target-xml
# scripts/dk.sh cargo build), image s3lite-oracle-py, volume s3lite-oracle-certs, network s3lite-oracle-net (see gen_go_oracle.sh).
set -uo pipefail
cd "$(dirname "$0")/../.."
export MSYS_NO_PATHCONV=1
SRC="$PWD"
if command -v cygpath >/dev/null 2>&1; then SRC="$(cygpath -w "$PWD")"; SEP='\'; else SEP='/'; fi
p() { echo "${SRC}${SEP}${1//\//$SEP}"; }
NET=s3lite-oracle-net
OUT=.check/xml_out; mkdir -p "$OUT"
KMSKEY="oracle-key:MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY="
TARGET_VOL="${SILO_TARGET_VOL:-silo-target-xml}"
RUST_BIN="${RUST_BIN:-/cargo-target/debug/s3lite}"
BOOT_TIMEOUT="${BOOT_TIMEOUT:-120}"

py() { docker run --rm -i --network $NET -v "$(p scripts/reference_oracle):/py:ro" -v "$(p .check):/chk" -w /py s3lite-oracle-py python "$@"; }

wait_ready() {
  py - <<PYEOF
import time, urllib3, requests, sys
urllib3.disable_warnings()
for _ in range($2):
    try:
        if requests.get("https://$1:9000/$H/health/ready", verify=False, timeout=2).status_code == 200:
            sys.exit(0)
    except Exception:
        pass
    time.sleep(1)
sys.exit("server $1 not ready")
PYEOF
}

start() { # start <go|rust> <name> <vol>
  local kind="$1" name="$2" vol="$3"
  docker rm -f "$name" >/dev/null 2>&1
  local P=S3LITE_ H; [ "$kind" = go ] && P=MINIO_; H=${P%_}; H=${H,,}
  if [ "$kind" = go ]; then
    docker run -d --name "$name" --network $NET -v "$vol:/data" -v s3lite-oracle-certs:/certs:ro -v "$(p .check/go_bin):/bin/gobin:ro" \
      -e ${P}ROOT_USER=oracleroot -e ${P}ROOT_PASSWORD=oraclerootsecret -e ${P}KMS_SECRET_KEY="$KMSKEY" -e ${P}CI_CD=1 \
      alpine /bin/gobin/silo-go server /data --address :9000 --certs-dir /certs >/dev/null
  else
    docker run -d --name "$name" --network $NET -v "$vol:/data" -v s3lite-oracle-certs:/certs:ro -v "$TARGET_VOL:/cargo-target:ro" \
      -e ${P}ROOT_USER=oracleroot -e ${P}ROOT_PASSWORD=oraclerootsecret -e ${P}KMS_SECRET_KEY="$KMSKEY" -e ${P}CI_CD=1 \
      -e RUST_BACKTRACE=1 -e VENDOR_COMPAT=minio -e S3LITE_INTERNAL_META_PREFIX=x-minio-internal- ${S3LITE_DEV_IMAGE:-silo-dev} "$RUST_BIN" server /data --address :9000 --certs-dir /certs >/dev/null
  fi
  if ! wait_ready "$name" "$BOOT_TIMEOUT"; then
    echo "!! $name did not become ready; last log lines:"; docker logs --tail 40 "$name" 2>&1; return 1
  fi
}

stop() { docker stop -t 60 "$1" >/dev/null; echo "$2 stop exit code: $(docker inspect -f '{{.State.ExitCode}}' "$1")"; docker logs "$1" > "$OUT/$2.server.log" 2>&1; docker rm "$1" >/dev/null; }
load_tar() { docker volume rm -f "$2" >/dev/null; docker volume create "$2" >/dev/null; docker run --rm -i -v "$2:/data" alpine tar -xf - -C /data < "$1"; }
export_vol() { docker run --rm -v "$1:/data:ro" alpine tar -C /data -cf - . > "$2"; }

fresh() { # fresh <go|rust>
  local kind="$1" name="s3lite-$1-xml" vol="s3lite-xml-fresh-$1"
  docker volume rm -f "$vol" >/dev/null; docker volume create "$vol" >/dev/null
  start "$kind" "$name" "$vol" || return 1
  py xml_probe.py "https://$name:9000" "/chk/xml_out/$kind.json" setup
  stop "$name" "fresh_$kind"
  export_vol "$vol" "$OUT/$kind.tar"
}

cross() { # cross <go|rust> <tar> <label>
  local kind="$1" name="s3lite-$1-xml" vol="s3lite-xml-cross-$3"
  load_tar "$2" "$vol"
  start "$kind" "$name" "$vol" || return 1
  py xml_probe.py "https://$name:9000" "/chk/xml_out/$3.json" read
  stop "$name" "$3"
  echo "errors/panics in $3 server log: $(grep -ci 'panic\|error' "$OUT/$3.server.log")"
}

case "${1:-all}" in
go-fresh) fresh go ;;
rust-fresh) fresh rust ;;
go-on-rust) cross go "$OUT/rust.tar" goonrust ;;
rust-on-go) cross rust "$OUT/go.tar" rustongo ;;
compare) py xml_compare.py /chk/xml_out ;;
all) fresh go && fresh rust && cross go "$OUT/rust.tar" goonrust && cross rust "$OUT/go.tar" rustongo && py xml_compare.py /chk/xml_out ;;
*) echo "unknown mode"; exit 2 ;;
esac
