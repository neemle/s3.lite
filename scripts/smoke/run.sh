#!/usr/bin/env bash
# Live smoke suite: boots the real s3lite binary in Docker and runs aws-cli v2 / boto3 against it.
#   scripts/smoke/run.sh build                 build the debug binary into /cargo-target/$S3LITE_TARGET_SUBDIR (default smoke)
#   scripts/smoke/run.sh single|chunked|tls|erasure|dist|stress|admin|all   run scenarios (output in .check/smoke_out/)
#   scripts/smoke/run.sh clean                 remove containers, volumes and the network of the suite
# env: S3LITE_TARGET_VOL (default silo-target-final), S3LITE_TARGET_SUBDIR (default smoke), SMOKE_PREFIX (default s3lite-smoke),
#      SMOKE_RELEASE=1 uses the release binary, ROUNDS=<n> stress rounds, KEEP=1 keeps containers after a scenario.
# Needs images silo-dev, amazon/aws-cli, python:3.12-slim (pulled), optionally $SMOKE_MC (an mc binary dir) for `admin`.
set -u
cd "$(dirname "$0")/../.."
. scripts/smoke/lib.sh
[ "${SMOKE_RELEASE:-0}" = 1 ] && SMOKE_BIN="/cargo-target/$SMOKE_SUBDIR/release/s3lite"
SM_ENV=(); SM_PYENV=()
KMS="-e MINIO_KMS_SECRET_KEY=smoke-key:bXlzbW9rZWtleW15c21va2VrZXlteXNtb2tla2V5MTI="
FAILED=0

summary() { # label logfile
  local s; s=$(grep -E '^SUMMARY' "$2" | tail -1); echo "== $1: ${s:-no summary}"; grep -E '^FAIL' "$2" | sed 's/^/   /'
  case "$s" in *"fail=0") ;; *) FAILED=1;; esac
}

finish() { # name logname : collect logs, scan, tear down
  sm_logs "$1" "$2"; sm_scan "$SMOKE_OUT/$2.log" || FAILED=1
}

scenario_single() {
  echo "### single drive (FS/XL), root credentials, KMS static key"
  sm_net; docker volume create "$SMOKE_PREFIX-d1" >/dev/null
  SM_ENV=($KMS)
  sm_server s1 -v "$SMOKE_PREFIX-d1:/data" -- server /data --address :9000 --console-address :9001
  sm_wait_ready s1 || { sm_logs s1 single; tail -30 "$SMOKE_OUT/single.log"; FAILED=1; return; }
  local ep="http://$SMOKE_PREFIX-s1:9000"
  docker run --rm --network "$SMOKE_NET" alpine sh -c "for p in live ready; do wget -q -S -O /dev/null $ep/minio/health/\$p 2>&1 | head -1; done"
  sm_aws aws_cases.sh "$ep" -e SSE=1 > "$SMOKE_OUT/single_aws.txt" 2>&1; summary "single/aws-cli" "$SMOKE_OUT/single_aws.txt"
  sm_py boto_cases.py "$ep" > "$SMOKE_OUT/single_boto.txt" 2>&1; summary "single/boto3" "$SMOKE_OUT/single_boto.txt"
  docker kill -s TERM "$SMOKE_PREFIX-s1" >/dev/null; timeout 60 docker wait "$SMOKE_PREFIX-s1" | sed 's/^/exit code on SIGTERM: /'
  finish s1 single
}

drives_args() { # n -> "-v vol:/dataN ..." created on demand
  local pre="$1" n="$2" i; for i in $(seq 1 "$n"); do docker volume create "$SMOKE_PREFIX-$pre$i" >/dev/null; printf -- '-v %s-%s%s:/data%s ' "$SMOKE_PREFIX" "$pre" "$i" "$i"; done
}

erasure_drive_report() {
  echo "-- drives $1:"
  docker exec "$SMOKE_PREFIX-e1" sh -c 'for d in 1 2 3 4; do echo "   data$d: heal-b xl.meta $(find /data$d/heal-b -name xl.meta 2>/dev/null | wc -l), format.json $(ls /data$d/.minio.sys/format.json 2>/dev/null | wc -l)"; done'
}

scenario_erasure() {
  echo "### 4-drive erasure, drive wipe + heal"
  sm_net; SM_ENV=($KMS)
  sm_server e1 $(drives_args e 4) -- server '/data{1...4}'
  sm_wait_ready e1 || { sm_logs e1 erasure; tail -30 "$SMOKE_OUT/erasure.log"; FAILED=1; return; }
  local ep="http://$SMOKE_PREFIX-e1:9000"
  SM_PYENV=(-e "SCENARIO=erasure" -e "CTR=$SMOKE_PREFIX-e1")
  sm_aws aws_cases.sh "$ep" -e SSE=1 > "$SMOKE_OUT/erasure_aws.txt" 2>&1; summary "erasure/aws-cli" "$SMOKE_OUT/erasure_aws.txt"
  # write data, wipe drive 2, read/write, heal
  sm_py heal_cases.py "$ep" prepare > "$SMOKE_OUT/erasure_heal1.txt" 2>&1; summary "erasure/prepare" "$SMOKE_OUT/erasure_heal1.txt"
  docker exec "$SMOKE_PREFIX-e1" sh -c 'rm -rf /data2/* /data2/.minio.sys 2>/dev/null; ls -A /data2 | wc -l' | sed 's#^#files left on wiped data2: #'
  sm_py heal_cases.py "$ep" after-wipe > "$SMOKE_OUT/erasure_heal2.txt" 2>&1; summary "erasure/after-wipe" "$SMOKE_OUT/erasure_heal2.txt"
  erasure_drive_report "no heal yet"
  local i; for i in $(seq 1 12); do sleep 5; [ "$(docker exec "$SMOKE_PREFIX-e1" sh -c 'find /data2/heal-b -name xl.meta 2>/dev/null | wc -l')" -ge 11 ] && break; done
  erasure_drive_report "after up to 60s of waiting for the background heal"
  sm_py heal_cases.py "$ep" heal > "$SMOKE_OUT/erasure_heal3.txt" 2>&1; summary "erasure/admin-heal" "$SMOKE_OUT/erasure_heal3.txt"
  erasure_drive_report "after admin heal"
  docker kill -s TERM "$SMOKE_PREFIX-e1" >/dev/null; timeout 60 docker wait "$SMOKE_PREFIX-e1" | sed 's/^/exit code on SIGTERM: /'
  finish e1 erasure
}

scenario_dist() {
  echo "### distributed, 2 nodes x 2 drives"
  sm_net; SM_ENV=($KMS)
  local n1="$SMOKE_PREFIX-n1" n2="$SMOKE_PREFIX-n2"
  local args=(server "http://$SMOKE_PREFIX-n{1...2}/data{1...2}")   # ONE pool of 4 drives; two arguments would make two pools
  sm_server n1 $(drives_args n1d 2) -- "${args[@]}"
  sm_server n2 $(drives_args n2d 2) -- "${args[@]}"
  sm_wait_ready n1 180 && sm_wait_ready n2 180 && sm_wait_api n1 && sm_wait_api n2 || { sm_logs n1 dist_n1; sm_logs n2 dist_n2; tail -30 "$SMOKE_OUT/dist_n1.log"; FAILED=1; return; }
  sm_py boto_cases.py "http://$n1:9000" presigned_put_get checksums multipart_checksum_and_copy_part stress_parallel_put_get stress_parallel_multipart > "$SMOKE_OUT/dist_boto.txt" 2>&1
  summary "dist/boto3 via n1" "$SMOKE_OUT/dist_boto.txt"
  sm_aws aws_cases.sh "http://$n2:9000" -e SSE=1 > "$SMOKE_OUT/dist_aws.txt" 2>&1; summary "dist/aws-cli via n2" "$SMOKE_OUT/dist_aws.txt"
  sm_py heal_cases.py "http://$n1:9000" prepare > "$SMOKE_OUT/dist_prep.txt" 2>&1; summary "dist/prepare via n1" "$SMOKE_OUT/dist_prep.txt"
  sm_py heal_cases.py "http://$n2:9000" read-only > "$SMOKE_OUT/dist_read.txt" 2>&1; summary "dist/read via n2" "$SMOKE_OUT/dist_read.txt"
  docker kill -s TERM "$n1" "$n2" >/dev/null; timeout 90 docker wait "$n1" "$n2" | sed 's/^/exit code on SIGTERM: /'
  finish n1 dist_n1; finish n2 dist_n2
}

scenario_stress() {
  echo "### stress on a single drive"
  sm_net; docker volume create "$SMOKE_PREFIX-st" >/dev/null; SM_ENV=($KMS)
  sm_server st -v "$SMOKE_PREFIX-st:/data" -- server /data
  sm_wait_ready st || { sm_logs st stress; FAILED=1; return; }
  sm_py boto_cases.py "http://$SMOKE_PREFIX-st:9000" stress_parallel_put_get stress_same_key_and_mixed stress_parallel_multipart cleanup \
    > "$SMOKE_OUT/stress_boto.txt" 2>&1
  summary "stress" "$SMOKE_OUT/stress_boto.txt"; grep 'stress took' "$SMOKE_OUT/stress_boto.txt"
  docker kill -s TERM "$SMOKE_PREFIX-st" >/dev/null; timeout 60 docker wait "$SMOKE_PREFIX-st" >/dev/null
  finish st stress
}

scenario_admin() {
  echo "### admin (mc if available, else the admin REST API through boto3 sigv4)"
  sm_net; docker volume create "$SMOKE_PREFIX-ad" >/dev/null; SM_ENV=($KMS)
  sm_server ad -v "$SMOKE_PREFIX-ad:/data" -- server /data
  sm_wait_ready ad || { sm_logs ad admin; FAILED=1; return; }
  local ep="http://$SMOKE_PREFIX-ad:9000"
  if [ -n "${SMOKE_MC:-}" ]; then
    docker run --rm --network "$SMOKE_NET" -v "$SMOKE_MC:/mcbin:ro" -v "$SMOKE_DIR_WIN:/smoke:ro" -e EP="$ep" -e AK=$SMOKE_USER -e SK=$SMOKE_PASS \
      --entrypoint sh silo-dev /smoke/mc_cases.sh > "$SMOKE_OUT/admin_mc.txt" 2>&1; summary "admin/mc" "$SMOKE_OUT/admin_mc.txt"
  fi
  sm_py admin_cases.py "$ep" > "$SMOKE_OUT/admin_rest.txt" 2>&1; summary "admin/rest" "$SMOKE_OUT/admin_rest.txt"
  docker kill -s TERM "$SMOKE_PREFIX-ad" >/dev/null; timeout 60 docker wait "$SMOKE_PREFIX-ad" >/dev/null
  finish ad admin
}

scenario_tls() {
  echo "### TLS single drive: aws-cli over https sends STREAMING-UNSIGNED-PAYLOAD-TRAILER (aws-chunked) bodies"
  sm_net; docker volume create "$SMOKE_PREFIX-tlsd" >/dev/null; docker volume create "$SMOKE_PREFIX-tlsc" >/dev/null; SM_ENV=($KMS)
  local host="$SMOKE_PREFIX-tl"
  docker run --rm -v "$SMOKE_PREFIX-tlsc:/c" silo-dev sh -c "openssl req -x509 -newkey rsa:2048 -nodes -keyout /c/private.key -out /c/public.crt -days 2 -subj /CN=$host -addext subjectAltName=DNS:$host >/dev/null 2>&1; ls /c"
  sm_server tl -v "$SMOKE_PREFIX-tlsd:/data" -v "$SMOKE_PREFIX-tlsc:/certs:ro" -- server /data --certs-dir /certs
  local i; for i in $(seq 1 90); do docker run --rm --network "$SMOKE_NET" -v "$SMOKE_PREFIX-tlsc:/certs:ro" alpine wget -q --ca-certificate=/certs/public.crt -O /dev/null "https://$host:9000/minio/health/ready" 2>/dev/null && break; sleep 1; done
  local ep="https://$host:9000"
  docker run --rm --network "$SMOKE_NET" --entrypoint bash -v "$SMOKE_DIR_WIN:/smoke:ro" -v "$SMOKE_PREFIX-tlsc:/certs:ro"     -e AWS_ACCESS_KEY_ID=$SMOKE_USER -e AWS_SECRET_ACCESS_KEY=$SMOKE_PASS -e AWS_DEFAULT_REGION=us-east-1 -e AWS_CA_BUNDLE=/certs/public.crt -e EP="$ep" -e SSE=1     amazon/aws-cli /smoke/aws_cases.sh > "$SMOKE_OUT/tls_aws.txt" 2>&1; summary "tls/aws-cli" "$SMOKE_OUT/tls_aws.txt"
  sm_py_image
  docker run --rm --network "$SMOKE_NET" -v "$SMOKE_DIR_WIN:/smoke:ro" -v "$SMOKE_PREFIX-tlsc:/certs:ro" -e EP="$ep" -e AK=$SMOKE_USER -e SK=$SMOKE_PASS     -e REQUESTS_CA_BUNDLE=/certs/public.crt -e AWS_CA_BUNDLE=/certs/public.crt "$SMOKE_PREFIX-py" python -W ignore -u /smoke/chunked_cases.py > "$SMOKE_OUT/tls_chunked.txt" 2>&1
  summary "tls/chunked" "$SMOKE_OUT/tls_chunked.txt"
  docker kill -s TERM "$host" >/dev/null; timeout 60 docker wait "$host" >/dev/null
  finish tl tls
}

scenario_chunked() {
  echo "### hand-built aws-chunked bodies (signed, signed+trailer, unsigned+trailer) and the negative cases"
  sm_net; docker volume create "$SMOKE_PREFIX-ck" >/dev/null; SM_ENV=()
  sm_server ck -v "$SMOKE_PREFIX-ck:/data" -- server /data
  sm_wait_ready ck || { sm_logs ck chunked; FAILED=1; return; }
  sm_py chunked_cases.py "http://$SMOKE_PREFIX-ck:9000" > "$SMOKE_OUT/chunked.txt" 2>&1; summary "chunked" "$SMOKE_OUT/chunked.txt"
  docker kill -s TERM "$SMOKE_PREFIX-ck" >/dev/null; timeout 60 docker wait "$SMOKE_PREFIX-ck" >/dev/null
  finish ck chunked
}

[ "${1:-}" = clean ] || sm_cleanup   # volumes of an earlier aborted run would keep their old format.json
case "${1:-all}" in
  build) S3LITE_TARGET_VOL="$SMOKE_TARGET_VOL" S3LITE_TARGET_SUBDIR="$SMOKE_SUBDIR" scripts/dk.sh cargo build --bin s3lite ${SMOKE_RELEASE:+--release};;
  clean) sm_cleanup;;
  single) scenario_single;; tls) scenario_tls;; chunked) scenario_chunked;; erasure) scenario_erasure;; dist) scenario_dist;; stress) scenario_stress;; admin) scenario_admin;;
  all) scenario_single; scenario_chunked; scenario_tls; scenario_erasure; scenario_dist; scenario_stress; scenario_admin;;
  *) sed -n 2,9p "$0"; exit 2;;
esac
[ "${KEEP:-0}" = 1 ] || sm_cleanup
echo "RESULT: $([ $FAILED = 0 ] && echo ok || echo FAILURES)"
exit $FAILED
