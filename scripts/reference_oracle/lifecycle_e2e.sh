#!/usr/bin/env bash
# Lifecycle scanner end-to-end (DOS-83 blocker 1): our scanner on a volume of the reference server with lifecycle
# rules must leave objects intact, and must expire exactly what the reference scanner expires.
#   1. The reference server creates buckets, objects and lifecycle rules on an empty volume (scanner cycle 30 min: nothing
#      runs), the version listing is dumped (pre.json) and the volume exported.
#   2. Copies of that volume are served by both servers with the scanner speed `fastest` (1 s cycle); each
#      waits for >= CYCLES finished bucket scans, then dumps the listing (one JSON file per server).
#   3. check: both listings are equal for every bucket, and the buckets whose rules do not apply are unchanged (== pre).
# Needs the reference binary (.check/go_bin/silo-go), the s3lite-oracle-py image/network/certs of oracle_run.sh and the Rust
# binary in a cargo target volume: SILO_TARGET_VOL=silo-target-lc scripts/dk.sh cargo build --bin s3lite
set -uo pipefail
cd "$(dirname "$0")/../.."
export MSYS_NO_PATHCONV=1
SRC="$PWD"
if command -v cygpath >/dev/null 2>&1; then SRC="$(cygpath -w "$PWD")"; SEP='\'; else SEP='/'; fi
p() { echo "${SRC}${SEP}${1//\//$SEP}"; }
NET=s3lite-oracle-net
OUT=.check/oracle_out/lifecycle_e2e; mkdir -p "$OUT"
CYCLES="${CYCLES:-3}"
TARGET_VOL="${SILO_TARGET_VOL:-silo-target-lc}"
RUST_BIN="${RUST_BIN:-/cargo-target/debug/s3lite}"
KMSKEY="oracle-key:MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY="

py() { docker run --rm -i --network $NET -v "$(p scripts/reference_oracle):/py:ro" -v "$(p .check):/chk" -w /py s3lite-oracle-py python -X utf8 "$@"; }

wait_ready() {
  py - <<PYEOF
import time, urllib3, requests, sys
urllib3.disable_warnings()
for _ in range(120):
    try:
        if requests.get("https://$1:9000/$H/health/ready", verify=False, timeout=2).status_code == 200:
            sys.exit(0)
    except Exception:
        pass
    time.sleep(1)
sys.exit("server $1 not ready")
PYEOF
}

start() { # start <go|rust> <name> <vol> <speed>
  local kind="$1" name="$2" vol="$3" speed="$4"
  docker rm -f "$name" >/dev/null 2>&1
  local P=S3LITE_ H; [ "$kind" = go ] && P=MINIO_; H=${P%_}; H=${H,,}
  local env=(-e ${P}ROOT_USER=oracleroot -e ${P}ROOT_PASSWORD=oraclerootsecret -e ${P}KMS_SECRET_KEY="$KMSKEY" -e ${P}CI_CD=1
             -e ${P}SCANNER_SPEED="$speed" -e ${P}PROMETHEUS_AUTH_TYPE=public -e RUST_BACKTRACE=1)
  if [ "$kind" = go ]; then
    docker run -d --name "$name" --network $NET -v "$vol:/data" -v s3lite-oracle-certs:/certs:ro -v "$(p .check/go_bin):/bin/gobin:ro" "${env[@]}" \
      alpine /bin/gobin/silo-go server /data --address :9000 --certs-dir /certs >/dev/null
  else
    docker run -d --name "$name" --network $NET -v "$vol:/data" -v s3lite-oracle-certs:/certs:ro -v "$TARGET_VOL:/cargo-target:ro" "${env[@]}" \
      -e VENDOR_COMPAT=minio -e S3LITE_INTERNAL_META_PREFIX=x-minio-internal- ${S3LITE_DEV_IMAGE:-silo-dev} "$RUST_BIN" server /data --address :9000 --certs-dir /certs >/dev/null
  fi
  wait_ready "$name" || { docker logs --tail 40 "$name" 2>&1; return 1; }
}

stop() { docker stop -t 60 "$1" >/dev/null; docker logs "$1" > "$OUT/$2.server.log" 2>&1; docker rm "$1" >/dev/null; }
load_tar() { docker volume rm -f "$2" >/dev/null; docker volume create "$2" >/dev/null; docker run --rm -i -v "$2:/data" alpine tar -xf - -C /data < "$1"; }
export_vol() { docker run --rm -v "$1:/data:ro" alpine tar -C /data -cf - . > "$2"; }

# 1. the reference server creates the volume
vol=s3lite-lc-e2e-gen; docker volume rm -f $vol >/dev/null; docker volume create $vol >/dev/null
start go s3lite-lc-gen $vol slowest || exit 1
py lifecycle_e2e.py setup https://s3lite-lc-gen:9000 || exit 1
py lifecycle_e2e.py dump https://s3lite-lc-gen:9000 /chk/oracle_out/lifecycle_e2e/pre.json || exit 1
stop s3lite-lc-gen gen
export_vol $vol "$OUT/lifecycle_e2e.tar"
docker volume rm -f $vol >/dev/null

# 2. each server scans a copy
for kind in go rust; do
  vol=s3lite-lc-e2e-$kind; load_tar "$OUT/lifecycle_e2e.tar" $vol
  start $kind s3lite-lc-$kind $vol fastest || exit 1
  py lifecycle_e2e.py wait https://s3lite-lc-$kind:9000 "$CYCLES" || { stop s3lite-lc-$kind $kind; exit 1; }
  # keep scanning a little longer: expiry tasks are asynchronous
  py - <<'PYEOF'
import time; time.sleep(15)
PYEOF
  py lifecycle_e2e.py wait https://s3lite-lc-$kind:9000 "$CYCLES" || { stop s3lite-lc-$kind $kind; exit 1; }
  py lifecycle_e2e.py dump https://s3lite-lc-$kind:9000 /chk/oracle_out/lifecycle_e2e/$kind.json || exit 1
  stop s3lite-lc-$kind $kind; docker volume rm -f $vol >/dev/null
done

# 3. compare
py - <<'PYEOF'
import json, sys
d = lambda n: json.load(open("/chk/oracle_out/lifecycle_e2e/%s.json" % n))
pre, go, rust = d("pre"), d("go"), d("rust")
bad = 0
for b in sorted(pre):
    ok_parity = go[b] == rust[b]
    unchanged = {n: x[b] == pre[b] for n, x in (("go", go), ("rust", rust))}
    print("%-30s rust==go:%-5s go unchanged:%-5s rust unchanged:%-5s" % (b, ok_parity, unchanged["go"], unchanged["rust"]))
    bad += not ok_parity
    if b in ("lc-days", "lc-dm", "lc-disabled", "lc-noncurrent", "lc-future", "lc-newer"):
        bad += not unchanged["rust"]  # rules that do not apply: nothing may change
for b in ("lc-date-prefix", "lc-date-tag", "lc-date-unversioned", "lc-date-disabled-and-enabled"):
    if go[b] == pre[b]:
        print("WARNING: the reference server did not expire anything in", b, "(expiry has not run yet: the check proves nothing there)"); bad += 1
print("RESULT:", "OK" if not bad else "FAILED (%d)" % bad)
sys.exit(1 if bad else 0)
PYEOF
