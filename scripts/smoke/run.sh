#!/usr/bin/env bash
# Live smoke suite: boots the real s3lite binary in Docker and runs aws-cli v2 / boto3 against it.
#   scripts/smoke/run.sh build                 build the debug binary into /cargo-target/$S3LITE_TARGET_SUBDIR (default smoke)
#   scripts/smoke/run.sh single|chunked|tls|erasure|dist|stress|admin|all   run scenarios (output in .check/smoke_out/)
#   scripts/smoke/run.sh core|repl|pools|bitrot|restart|interop|mixed|all2      wave 2 (admin calls are curl --aws-sigv4 REST calls; interop/mixed need SMOKE_GO=<dir with the Go reference server binary>, SKIP without)
#   scripts/smoke/run.sh clean                 remove containers, volumes and the network of the suite
# env: S3LITE_TARGET_VOL (default silo-target-final), S3LITE_TARGET_SUBDIR (default smoke), SMOKE_PREFIX (default s3lite-smoke),
#      SMOKE_RELEASE=1 uses the release binary, ROUNDS=<n> stress rounds, KEEP=1 keeps containers after a scenario.
# Needs images silo-dev, amazon/aws-cli, python:3.12-slim (pulled; the suite image adds curl and the crypto libs).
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
  sm_helper audit w2_hook.py   # webhook receiver of the audit log (audit_cases.py)
  sm_wait_http "http://$SMOKE_PREFIX-audit:8080/events" || { echo "audit receiver not up"; FAILED=1; return; }
  # virtual-host style requests under the domain (auth_cases.py), the audit log of every request to the receiver
  SM_ENV=($KMS -e S3LITE_DOMAIN=smoke.s3.local -e S3LITE_AUDIT_WEBHOOK_ENABLE_AUDIT=on -e "S3LITE_AUDIT_WEBHOOK_ENDPOINT_AUDIT=http://$SMOKE_PREFIX-audit:8080/")
  sm_server s1 -v "$SMOKE_PREFIX-d1:/data" -- server /data --address :9000 --console-address :9001
  sm_wait_ready s1 || { sm_logs s1 single; tail -30 "$SMOKE_OUT/single.log"; FAILED=1; return; }
  local ep="http://$SMOKE_PREFIX-s1:9000"
  docker run --rm --network "$SMOKE_NET" alpine sh -c "for p in live ready; do wget -q -S -O /dev/null $ep/minio/health/\$p 2>&1 | head -1; done"
  sm_aws aws_cases.sh "$ep" -e SSE=1 > "$SMOKE_OUT/single_aws.txt" 2>&1; summary "single/aws-cli" "$SMOKE_OUT/single_aws.txt"
  sm_py boto_cases.py "$ep" > "$SMOKE_OUT/single_boto.txt" 2>&1; summary "single/boto3" "$SMOKE_OUT/single_boto.txt"
  sm_py list_bucket_cases.py "$ep" > "$SMOKE_OUT/single_lists.txt" 2>&1; summary "single/listings+buckets" "$SMOKE_OUT/single_lists.txt"
  SM_PYENV=(-e S3_DOMAIN=smoke.s3.local)
  sm_py auth_cases.py "$ep" > "$SMOKE_OUT/single_auth.txt" 2>&1; summary "single/auth" "$SMOKE_OUT/single_auth.txt"
  SM_PYENV=(-e "AUDIT_EP=http://$SMOKE_PREFIX-audit:8080")
  sm_py audit_cases.py "$ep" > "$SMOKE_OUT/single_audit.txt" 2>&1; summary "single/audit" "$SMOKE_OUT/single_audit.txt"
  SM_PYENV=(); docker rm -f "$SMOKE_PREFIX-audit" >/dev/null 2>&1
  docker kill -s TERM "$SMOKE_PREFIX-s1" >/dev/null; timeout 60 docker wait "$SMOKE_PREFIX-s1" | sed 's/^/exit code on SIGTERM: /'
  finish s1 single
}

drives_args() { # n -> "-v vol:/dataN ..." created on demand
  local pre="$1" n="$2" i; for i in $(seq 1 "$n"); do docker volume create "$SMOKE_PREFIX-$pre$i" >/dev/null; printf -- '-v %s-%s%s:/data%s ' "$SMOKE_PREFIX" "$pre" "$i" "$i"; done
}

erasure_drive_report() {
  echo "-- drives $1:"
  docker exec "$SMOKE_PREFIX-e1" sh -c 'for d in 1 2 3 4; do echo "   data$d: heal-b xl.meta $(find /data$d/heal-b -name xl.meta 2>/dev/null | wc -l), format.json $(ls /data$d/.s3lite.sys/format.json 2>/dev/null | wc -l)"; done'
}

scenario_erasure() {
  echo "### 4-drive erasure, drive wipe + heal"
  sm_net; SM_ENV=($KMS -e S3LITE_COMPLETE_KEEPALIVE_AFTER_MS=0)  # every CompleteMultipartUpload answers through the keep-alive reply
  sm_server e1 $(drives_args e 4) -- server '/data{1...4}'
  sm_wait_ready e1 || { sm_logs e1 erasure; tail -30 "$SMOKE_OUT/erasure.log"; FAILED=1; return; }
  local ep="http://$SMOKE_PREFIX-e1:9000"
  SM_PYENV=(-e "SCENARIO=erasure" -e "CTR=$SMOKE_PREFIX-e1")
  sm_aws aws_cases.sh "$ep" -e SSE=1 > "$SMOKE_OUT/erasure_aws.txt" 2>&1; summary "erasure/aws-cli" "$SMOKE_OUT/erasure_aws.txt"
  sm_py list_bucket_cases.py "$ep" > "$SMOKE_OUT/erasure_lists.txt" 2>&1; summary "erasure/listings+buckets" "$SMOKE_OUT/erasure_lists.txt"
  # write data, wipe drive 2, read/write, heal
  sm_py heal_cases.py "$ep" prepare > "$SMOKE_OUT/erasure_heal1.txt" 2>&1; summary "erasure/prepare" "$SMOKE_OUT/erasure_heal1.txt"
  docker exec "$SMOKE_PREFIX-e1" sh -c 'rm -rf /data2/* /data2/.s3lite.sys 2>/dev/null; ls -A /data2 | wc -l' | sed 's#^#files left on wiped data2: #'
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
  echo "### admin REST API (info, health, metrics, typed errors, KMS, STS)"
  sm_net; docker volume create "$SMOKE_PREFIX-ad" >/dev/null; SM_ENV=($KMS)
  sm_server ad -v "$SMOKE_PREFIX-ad:/data" -- server /data
  sm_wait_ready ad || { sm_logs ad admin; FAILED=1; return; }
  local ep="http://$SMOKE_PREFIX-ad:9000"
  sm_py admin_cases.py "$ep" > "$SMOKE_OUT/admin_rest.txt" 2>&1; summary "admin/rest" "$SMOKE_OUT/admin_rest.txt"
  sm_py iam_cases.py "$ep" > "$SMOKE_OUT/admin_iam.txt" 2>&1; summary "admin/iam" "$SMOKE_OUT/admin_iam.txt"
  docker kill -s TERM "$SMOKE_PREFIX-ad" >/dev/null; timeout 60 docker wait "$SMOKE_PREFIX-ad" >/dev/null
  finish ad admin
}

scenario_adminsplit() {
  echo "### management APIs on their own listener (--admin-address)"
  sm_net; docker volume create "$SMOKE_PREFIX-as" >/dev/null; SM_ENV=($KMS)
  sm_server as -v "$SMOKE_PREFIX-as:/data" -- server /data --address :9000 --admin-address :9100
  sm_wait_ready as || { sm_logs as adminsplit; FAILED=1; return; }
  SM_PYENV=(-e EP_ADMIN="http://$SMOKE_PREFIX-as:9100"); sm_py admin_split_cases.py "http://$SMOKE_PREFIX-as:9000" > "$SMOKE_OUT/adminsplit.txt" 2>&1; summary "adminsplit" "$SMOKE_OUT/adminsplit.txt"; SM_PYENV=()
  docker kill -s TERM "$SMOKE_PREFIX-as" >/dev/null; timeout 60 docker wait "$SMOKE_PREFIX-as" >/dev/null
  finish as adminsplit
}

scenario_tls() {
  echo "### TLS single drive: aws-cli over https sends STREAMING-UNSIGNED-PAYLOAD-TRAILER (aws-chunked) bodies"
  sm_net; docker volume create "$SMOKE_PREFIX-tlsd" >/dev/null; docker volume create "$SMOKE_PREFIX-tlsc" >/dev/null; SM_ENV=($KMS)
  local host="$SMOKE_PREFIX-tl"
  docker run --rm -v "$SMOKE_PREFIX-tlsc:/c" ${S3LITE_DEV_IMAGE:-silo-dev} sh -c "openssl req -x509 -newkey rsa:2048 -nodes -keyout /c/private.key -out /c/public.crt -days 2 -subj /CN=$host -addext subjectAltName=DNS:$host >/dev/null 2>&1; ls /c"
  sm_server tl -v "$SMOKE_PREFIX-tlsd:/data" -v "$SMOKE_PREFIX-tlsc:/certs:ro" -- server /data --certs-dir /certs
  local i; for i in $(seq 1 90); do docker run --rm --network "$SMOKE_NET" -v "$SMOKE_PREFIX-tlsc:/certs:ro" alpine wget -q --ca-certificate=/certs/public.crt -O /dev/null "https://$host:9000/minio/health/ready" 2>/dev/null && break; sleep 1; done
  local ep="https://$host:9000"
  docker run --rm --network "$SMOKE_NET" --entrypoint bash -v "$SMOKE_DIR_WIN:/smoke:ro" -v "$SMOKE_PREFIX-tlsc:/certs:ro"     -e AWS_ACCESS_KEY_ID=$SMOKE_USER -e AWS_SECRET_ACCESS_KEY=$SMOKE_PASS -e AWS_DEFAULT_REGION=us-east-1 -e AWS_CA_BUNDLE=/certs/public.crt -e EP="$ep" -e SSE=1     amazon/aws-cli /smoke/aws_cases.sh > "$SMOKE_OUT/tls_aws.txt" 2>&1; summary "tls/aws-cli" "$SMOKE_OUT/tls_aws.txt"
  sm_py_image
  docker run --rm --network "$SMOKE_NET" -v "$SMOKE_DIR_WIN:/smoke:ro" -v "$SMOKE_PREFIX-tlsc:/certs:ro" -e EP="$ep" -e AK=$SMOKE_USER -e SK=$SMOKE_PASS     -e REQUESTS_CA_BUNDLE=/certs/public.crt -e AWS_CA_BUNDLE=/certs/public.crt "$SMOKE_PREFIX-py" python -W ignore -u /smoke/chunked_cases.py > "$SMOKE_OUT/tls_chunked.txt" 2>&1
  summary "tls/chunked" "$SMOKE_OUT/tls_chunked.txt"
  # SSE-C (keys in headers: TLS only) through the write pipeline
  docker run --rm --network "$SMOKE_NET" -v "$SMOKE_DIR_WIN:/smoke:ro" -v "$SMOKE_PREFIX-tlsc:/certs:ro" -e EP="$ep" -e AK=$SMOKE_USER -e SK=$SMOKE_PASS     -e REQUESTS_CA_BUNDLE=/certs/public.crt -e AWS_CA_BUNDLE=/certs/public.crt "$SMOKE_PREFIX-py" python -W ignore -u /smoke/boto_cases.py write_pipeline > "$SMOKE_OUT/tls_boto.txt" 2>&1
  summary "tls/boto3 write_pipeline" "$SMOKE_OUT/tls_boto.txt"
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

# ---- wave 2 scenarios -----------------------------------------------------------------------------------------------------
# env: W2_CASES="case1 case2" limits the python cases of `core`.
w2_summary() { summary "$1" "$2"; }

scenario_core() {
  echo "### core2: ILM expiry/transition, object lock, scanner usage + quota, webhook notify, STS, OIDC, SFTP/FTP, console, metrics, batch"
  sm_net; SM_ENV=($KMS)
  local host="$SMOKE_PREFIX-core" tier="$SMOKE_PREFIX-tier"
  docker volume create "$SMOKE_PREFIX-cored" >/dev/null; docker volume create "$SMOKE_PREFIX-tierd" >/dev/null; docker volume create "$SMOKE_PREFIX-keys" >/dev/null
  docker run --rm -v "$SMOKE_PREFIX-keys:/k" ${S3LITE_DEV_IMAGE:-silo-dev} sh -c 'ssh-keygen -q -t ed25519 -N "" -f /k/host_ed25519 && chmod 644 /k/host_ed25519 && ls /k' >/dev/null
  sm_helper hook w2_hook.py; sm_helper oidc w2_oidc.py
  SM_ENV=()
  sm_server tier -v "$SMOKE_PREFIX-tierd:/data" -- server /data
  SM_ENV=($KMS -e MINIO_SCANNER_SPEED=fastest -e MINIO_SCANNER_CYCLE=5s -e MINIO_PROMETHEUS_AUTH_TYPE=public
    -e MINIO_NOTIFY_WEBHOOK_ENABLE_w1=on -e MINIO_NOTIFY_WEBHOOK_ENDPOINT_w1=http://$SMOKE_PREFIX-hook:8080/
    -e MINIO_IDENTITY_OPENID_CONFIG_URL=http://$SMOKE_PREFIX-oidc:8080/.well-known/openid-configuration
    -e MINIO_IDENTITY_OPENID_CLIENT_ID=smoke-client -e MINIO_IDENTITY_OPENID_CLAIM_NAME=policy)
  sm_server core -v "$SMOKE_PREFIX-cored:/data" -v "$SMOKE_PREFIX-keys:/keys:ro" -- server /data --address :9000 --console-address :9001 \
    --sftp=address=:8022 --sftp=ssh-private-key=/keys/host_ed25519 --ftp=address=:8021 --ftp=passive-port-range=30000-30010
  sm_ready_api tier && sm_ready_api core && sm_wait_http "http://$SMOKE_PREFIX-hook:8080/" && sm_wait_http "http://$SMOKE_PREFIX-oidc:8080/jwks" \
    || { FAILED=1; return; }
  SM_PYENV=(-e TIER_EP=http://$tier:9000 -e TAK=$SMOKE_USER -e TSK=$SMOKE_PASS -e HOOK=http://$SMOKE_PREFIX-hook:8080
            -e OIDC=http://$SMOKE_PREFIX-oidc:8080 -e HOSTN=$host)
  sm_w2 w2_core.py "http://$host:9000" ${W2_CASES:-} > "$SMOKE_OUT/core_w2.txt" 2>&1; w2_summary "core2" "$SMOKE_OUT/core_w2.txt"
  sm_logs core core2; sm_logs tier core2_tier; sm_logs hook core2_hook; sm_logs oidc core2_oidc
  docker kill -s TERM "$host" "$tier" >/dev/null; timeout 60 docker wait "$host" "$tier" | sed 's/^/exit code on SIGTERM: /'
  sm_logs core core2; sm_logs tier core2_tier
  sm_scan "$SMOKE_OUT/core2.log" || FAILED=1; sm_scan "$SMOKE_OUT/core2_tier.log" || FAILED=1
}

scenario_repl() {
  echo "### replication: bucket replication A -> B (existing objects, deletes, metadata, target down), then site replication C <-> D"
  sm_net; SM_ENV=($KMS)
  local ra="$SMOKE_PREFIX-ra" rb="$SMOKE_PREFIX-rb" rc="$SMOKE_PREFIX-rc" rd="$SMOKE_PREFIX-rd" n
  # existing objects and failed replications are picked up by the scanner (and the MRF queue): a short cycle keeps the waits small
  SM_ENV=($KMS -e MINIO_SCANNER_SPEED=fastest -e MINIO_SCANNER_CYCLE=5s)
  for n in ra rb rc rd; do docker volume create "$SMOKE_PREFIX-${n}d" >/dev/null; sm_server $n -v "$SMOKE_PREFIX-${n}d:/data" -- server /data; done
  for n in ra rb rc rd; do sm_ready_api $n || { FAILED=1; return; }; done
  SM_PYENV=(-e BEP=http://$rb:9000 -e HOSTB=$rb)
  [ "${REPL_ONLY:-}" = site ] || scenario_repl_bucket "$ra" "$rb"
  [ "${REPL_ONLY:-}" = bucket ] || scenario_repl_site "$rc" "$rd"
  docker kill -s TERM "$ra" "$rb" "$rc" "$rd" >/dev/null; timeout 90 docker wait "$ra" "$rb" "$rc" "$rd" >/dev/null
  for n in ra rb rc rd; do sm_logs $n repl_$n; sm_scan "$SMOKE_OUT/repl_$n.log" || FAILED=1; done
}

# bucket replication A -> B (the target goes down and comes back)
scenario_repl_bucket() { # ra rb
  local ra="$1" rb="$2"
  sm_w2 w2_repl.py "http://$ra:9000" bucket_basic bucket_delete bucket_ilm_expiry bucket_purge_barrier bucket_existing bucket_update bucket_status bucket_down_setup > "$SMOKE_OUT/repl_bucket.txt" 2>&1
  summary "repl/bucket" "$SMOKE_OUT/repl_bucket.txt"
  docker stop -t 10 "$rb" >/dev/null
  sm_w2 w2_repl.py "http://$ra:9000" bucket_down_put > "$SMOKE_OUT/repl_down_put.txt" 2>&1; summary "repl/put-while-target-down" "$SMOKE_OUT/repl_down_put.txt"
  docker start "$rb" >/dev/null; sm_ready_api rb || { FAILED=1; return; }
  sm_w2 w2_repl.py "http://$ra:9000" bucket_down_verify > "$SMOKE_OUT/repl_down_verify.txt" 2>&1; summary "repl/target-back" "$SMOKE_OUT/repl_down_verify.txt"
}

# site replication C <-> D (REPL_ONLY=site runs only this part, REPL_ONLY=bucket only the bucket part)
scenario_repl_site() { # rc rd
  SM_PYENV=(-e BEP=http://$2:9000 -e HOSTB=$2)
  sm_w2 w2_repl.py "http://$1:9000" site > "$SMOKE_OUT/repl_site.txt" 2>&1; summary "repl/site" "$SMOKE_OUT/repl_site.txt"
}

scenario_pools() {
  echo "### two pools on one node: fill, rebalance, decommission of pool 1, restart"
  sm_net; SM_ENV=($KMS)
  local p="$SMOKE_PREFIX-p1" ep="http://$SMOKE_PREFIX-p1:9000" cnt='for d in $@; do find /data$d/poolb -name xl.meta 2>/dev/null; done | wc -l'
  sm_server p1 $(drives_args pd 8) -- server '/data{1...4}' '/data{5...8}'
  sm_ready_api p1 || { FAILED=1; return; }
  sm_w2 w2_pools.py "$ep" fill > "$SMOKE_OUT/pools_fill.txt" 2>&1; summary "pools/fill" "$SMOKE_OUT/pools_fill.txt"
  echo "   xl.meta per pool before: pool1 $(docker exec $p sh -c "$cnt" _ 1 2 3 4), pool2 $(docker exec $p sh -c "$cnt" _ 5 6 7 8)"
  sm_w2 w2_pools.py "$ep" rebalance > "$SMOKE_OUT/pools_rebalance.txt" 2>&1; summary "pools/rebalance" "$SMOKE_OUT/pools_rebalance.txt"
  echo "   xl.meta per pool after rebalance: pool1 $(docker exec $p sh -c "$cnt" _ 1 2 3 4), pool2 $(docker exec $p sh -c "$cnt" _ 5 6 7 8)"
  sm_w2 w2_pools.py "$ep" decom > "$SMOKE_OUT/pools_decom.txt" 2>&1; summary "pools/decommission" "$SMOKE_OUT/pools_decom.txt"
  local c1 c2; c1=$(docker exec $p sh -c "$cnt" _ 1 2 3 4); c2=$(docker exec $p sh -c "$cnt" _ 5 6 7 8)
  echo "   xl.meta per pool after decommission: pool1 $c1, pool2 $c2"
  if [ "$c1" = 0 ] && [ "$c2" -gt 0 ]; then echo "PASS pools-decommissioned-pool-is-empty"; else echo "FAIL pools-decommissioned-pool-is-empty :: pool1 $c1 pool2 $c2"; FAILED=1; fi
  docker restart -t 20 "$p" >/dev/null; sm_ready_api p1 || { FAILED=1; return; }
  sm_w2 w2_pools.py "$ep" verify-all > "$SMOKE_OUT/pools_restart.txt" 2>&1; summary "pools/restart" "$SMOKE_OUT/pools_restart.txt"
  docker kill -s TERM "$p" >/dev/null; timeout 60 docker wait "$p" >/dev/null
  finish p1 pools
}

BITFLIP='printf "\377\377\377\377\377\377\377\377" | dd of=$f bs=1 conv=notrunc 2>/dev/null'

scenario_bitrot() {
  echo "### 4-drive erasure: bitrot / missing shard / lost object dir / corrupt xl.meta, background + deep heal"
  sm_net; SM_ENV=($KMS)
  local c="$SMOKE_PREFIX-bt" ep="http://$SMOKE_PREFIX-bt:9000" i
  sm_server bt $(drives_args bd 4) -- server '/data{1...4}'
  sm_ready_api bt || { FAILED=1; return; }
  local ex="docker exec $c sh -c"
  sm_w2 w2_bitrot.py "$ep" prepare > "$SMOKE_OUT/bitrot_prepare.txt" 2>&1; summary "bitrot/prepare" "$SMOKE_OUT/bitrot_prepare.txt"
  local snap='for d in 1 2 3 4; do for o in A B C; do for f in /data$d/bitb/$o/*/part.*; do sha256sum $f; done; done; done'
  $ex "$snap" > "$SMOKE_OUT/bitrot_parts_before.txt"; echo "   part files before: $(wc -l < "$SMOKE_OUT/bitrot_parts_before.txt")"
  $ex 'f=$(ls /data1/bitb/A/*/part.1); printf "\377\377\377\377\377\377\377\377" | dd of=$f bs=1 seek=5000 conv=notrunc 2>/dev/null; echo flipped $f'
  $ex 'f=$(ls /data2/bitb/B/*/part.1); rm -f $f; echo removed $f'
  $ex 'rm -rf /data3/bitb/C; echo removed object dir data3/C'
  $ex 'f=/data4/bitb/D/xl.meta; sz=$(stat -c %s $f); printf "\377\377\377\377\377\377\377\377" | dd of=$f bs=1 seek=$((sz-2000)) conv=notrunc 2>/dev/null; echo flipped $f size $sz'
  sm_w2 w2_bitrot.py "$ep" verify corrupted > "$SMOKE_OUT/bitrot_read1.txt" 2>&1; summary "bitrot/read-with-damage" "$SMOKE_OUT/bitrot_read1.txt"
  for i in $(seq 1 12); do sleep 5; $ex "$snap" > "$SMOKE_OUT/bitrot_parts_now.txt" 2>/dev/null; cmp -s "$SMOKE_OUT/bitrot_parts_before.txt" "$SMOKE_OUT/bitrot_parts_now.txt" && break; done
  if cmp -s "$SMOKE_OUT/bitrot_parts_before.txt" "$SMOKE_OUT/bitrot_parts_now.txt"; then echo "PASS bitrot-background-heal-restored-parts-after-read (${i}x5s)"
  else echo "INFO bitrot-background-heal did not restore every part within 60 s (deep heal follows)"; fi
  sm_w2 w2_bitrot.py "$ep" deep-heal > "$SMOKE_OUT/bitrot_heal.txt" 2>&1; summary "bitrot/deep-heal" "$SMOKE_OUT/bitrot_heal.txt"; grep 'heal output' "$SMOKE_OUT/bitrot_heal.txt"
  $ex "$snap" > "$SMOKE_OUT/bitrot_parts_after.txt"
  if cmp -s "$SMOKE_OUT/bitrot_parts_before.txt" "$SMOKE_OUT/bitrot_parts_after.txt"; then echo "PASS bitrot-heal-restored-every-part-byte-identical"
  else echo "FAIL bitrot-heal-restored-every-part-byte-identical"; diff "$SMOKE_OUT/bitrot_parts_before.txt" "$SMOKE_OUT/bitrot_parts_after.txt" | head; FAILED=1; fi
  for i in 1 2 3; do $ex "f=\$(ls /data$i/bitb/E/*/part.1); printf '\377\377\377\377\377\377\377\377' | dd of=\$f bs=1 seek=5000 conv=notrunc 2>/dev/null"; done
  sm_w2 w2_bitrot.py "$ep" unreadable > "$SMOKE_OUT/bitrot_unreadable.txt" 2>&1; summary "bitrot/beyond-parity" "$SMOKE_OUT/bitrot_unreadable.txt"; grep 'error:' "$SMOKE_OUT/bitrot_unreadable.txt"
  docker kill -s TERM "$c" >/dev/null; timeout 60 docker wait "$c" >/dev/null
  finish bt bitrot
}

scenario_restart() {
  echo "### kill -9 in the middle of PUTs, restart on the same drive, IAM / config / bucket metadata survive"
  sm_net; SM_ENV=($KMS)
  local c="$SMOKE_PREFIX-rs" ep="http://$SMOKE_PREFIX-rs:9000"
  docker volume create "$SMOKE_PREFIX-rsd" >/dev/null; docker volume create "$SMOKE_PREFIX-rst" >/dev/null
  sm_server rs -v "$SMOKE_PREFIX-rsd:/data" -- server /data
  sm_ready_api rs || { FAILED=1; return; }
  SM_PYENV=(-v "$SMOKE_PREFIX-rst:/state")
  sm_w2 w2_restart.py "$ep" prepare > "$SMOKE_OUT/restart_prepare.txt" 2>&1; summary "restart/prepare" "$SMOKE_OUT/restart_prepare.txt"
  sm_py_image
  docker run -d --name "$SMOKE_PREFIX-rshammer" --network "$SMOKE_NET" -v "$SMOKE_DIR_WIN:/smoke:ro" -v "$SMOKE_PREFIX-rst:/state" \
    -e EP="$ep" -e AK=$SMOKE_USER -e SK=$SMOKE_PASS "$SMOKE_PREFIX-py" python -u /smoke/w2_restart.py hammer >/dev/null
  sleep 8; echo "   hammer state files: $(docker run --rm -v "$SMOKE_PREFIX-rst:/s" alpine sh -c 'ls /s | wc -l')"
  docker kill -s KILL "$c" >/dev/null; echo "   server killed with SIGKILL"
  timeout 90 docker wait "$SMOKE_PREFIX-rshammer" >/dev/null; docker logs "$SMOKE_PREFIX-rshammer" 2>&1 | tail -2
  docker start "$c" >/dev/null; sm_ready_api rs || { FAILED=1; return; }
  docker exec "$c" sh -c 'echo "   .s3lite.sys/tmp entries after restart: $(ls -A /data/.s3lite.sys/tmp 2>/dev/null | wc -l); multipart dirs: $(ls -A /data/.s3lite.sys/multipart 2>/dev/null | wc -l)"'
  sm_w2 w2_restart.py "$ep" verify > "$SMOKE_OUT/restart_verify.txt" 2>&1; summary "restart/verify" "$SMOKE_OUT/restart_verify.txt"; grep '^   ' "$SMOKE_OUT/restart_verify.txt"
  docker kill -s KILL "$c" >/dev/null; docker start "$c" >/dev/null; sm_ready_api rs || { FAILED=1; return; }
  sm_w2 w2_restart.py "$ep" verify > "$SMOKE_OUT/restart_verify2.txt" 2>&1; summary "restart/verify-after-second-kill" "$SMOKE_OUT/restart_verify2.txt"
  docker kill -s TERM "$c" >/dev/null; timeout 60 docker wait "$c" >/dev/null
  finish rs restart
}

sm_go_server() { # name [-v vol:/path]... -- server-args ; the Go reference binary ($SMOKE_GO/minio) in an alpine container
  local name="$SMOKE_PREFIX-$1"; shift
  local vols=()
  while [ "$1" != "--" ]; do vols+=("$1" "$2"); shift 2; done; shift
  docker rm -f "$name" >/dev/null 2>&1
  docker run -d --name "$name" --network "$SMOKE_NET" "${vols[@]}" -v "${SMOKE_GO:?}:/gobin:ro" -e MINIO_ROOT_USER=$SMOKE_USER \
    -e MINIO_ROOT_PASSWORD=$SMOKE_PASS "${SM_ENV[@]}" alpine /gobin/minio "$@" >/dev/null
}

scenario_interop() {
  echo "### interop with the Go reference (upstream server built by go install): replication both ways, admin and S3 behaviour side by side"
  [ -f "${SMOKE_GO:-/nonexistent}/minio" ] || { echo "SKIP interop: no ${SMOKE_GO:-<unset>}/minio (go install github.com/minio/minio@latest)"; return; }
  sm_net; SM_ENV=($KMS)
  local rs="$SMOKE_PREFIX-ir" go="$SMOKE_PREFIX-ig"
  docker volume create "$SMOKE_PREFIX-ird" >/dev/null; docker volume create "$SMOKE_PREFIX-igd" >/dev/null
  sm_server ir -v "$SMOKE_PREFIX-ird:/data" -- server /data
  SM_ENV=(); sm_go_server ig -v "$SMOKE_PREFIX-igd:/data" -- server /data --address :9000 --console-address :9001
  sm_ready_api ir || { FAILED=1; return; }
  local i; for i in $(seq 1 60); do sm_wait_http "http://$go:9000/minio/health/live" 2 && break; done
  sm_wait_api ig || { docker logs "$go" 2>&1 | tail -5; FAILED=1; return; }
  SM_PYENV=(-e BEP=http://$go:9000 -e HOSTB=$go)
  sm_w2 w2_repl.py "http://$rs:9000" bucket_basic bucket_delete bucket_existing bucket_update > "$SMOKE_OUT/interop_rust_to_go.txt" 2>&1; summary "interop/rust->go replication" "$SMOKE_OUT/interop_rust_to_go.txt"
  SM_PYENV=(-e BEP=http://$rs:9000 -e HOSTB=$rs)
  sm_w2 w2_repl.py "http://$go:9000" bucket_basic bucket_delete bucket_existing bucket_update > "$SMOKE_OUT/interop_go_to_rust.txt" 2>&1; summary "interop/go->rust replication" "$SMOKE_OUT/interop_go_to_rust.txt"
  docker kill -s TERM "$rs" "$go" >/dev/null; timeout 60 docker wait "$rs" "$go" >/dev/null
  sm_logs ir interop_rust; sm_logs ig interop_go; sm_scan "$SMOKE_OUT/interop_rust.log" || FAILED=1
}

scenario_mixed() {
  echo "### mixed cluster attempt: one Rust node and one Go node (upstream server from go install, not the Go oracle binary) in ONE erasure set"
  [ -f "${SMOKE_GO:-/nonexistent}/minio" ] || { echo "SKIP mixed: no ${SMOKE_GO:-<unset>}/minio"; return; }
  sm_net; SM_ENV=($KMS)
  local n1="$SMOKE_PREFIX-m1" n2="$SMOKE_PREFIX-m2" args="http://$SMOKE_PREFIX-m{1...2}/data{1...2}"
  docker volume create "$SMOKE_PREFIX-m1a" >/dev/null; docker volume create "$SMOKE_PREFIX-m1b" >/dev/null
  docker volume create "$SMOKE_PREFIX-m2a" >/dev/null; docker volume create "$SMOKE_PREFIX-m2b" >/dev/null
  sm_server m1 -v "$SMOKE_PREFIX-m1a:/data1" -v "$SMOKE_PREFIX-m1b:/data2" -- server "$args"
  SM_ENV=(); sm_go_server m2 -v "$SMOKE_PREFIX-m2a:/data1" -v "$SMOKE_PREFIX-m2b:/data2" -- server "$args"
  local i ok=0; for i in $(seq 1 60); do
    docker run --rm --network "$SMOKE_NET" alpine wget -q -O /dev/null "http://$n1:9000/minio/health/ready" 2>/dev/null && docker run --rm --network "$SMOKE_NET" alpine wget -q -O /dev/null "http://$n2:9000/minio/health/ready" 2>/dev/null && { ok=1; break; }; sleep 2; done
  echo "ready after $((i*2)) s: $ok"
  sm_logs m1 mixed_rust; docker logs "$n2" > "$SMOKE_OUT/mixed_go.log" 2>&1
  if [ $ok = 1 ]; then sm_w2 boto_cases.py "http://$n1:9000" presigned_put_get checksums > "$SMOKE_OUT/mixed_boto.txt" 2>&1; summary "mixed/boto3 via the Rust node" "$SMOKE_OUT/mixed_boto.txt"
  else echo "RESULT-NOTE mixed cluster did not form: rust log tail:"; grep -v '^ ' "$SMOKE_OUT/mixed_rust.log" | tail -4 | cut -c1-200; echo "go log tail:"; tail -4 "$SMOKE_OUT/mixed_go.log" | cut -c1-200; fi
  docker kill "$n1" "$n2" >/dev/null 2>&1
}

[ "${1:-}" = clean ] || sm_cleanup   # volumes of an earlier aborted run would keep their old format.json
case "${1:-all}" in
  build) S3LITE_TARGET_VOL="$SMOKE_TARGET_VOL" S3LITE_TARGET_SUBDIR="$SMOKE_SUBDIR" scripts/dk.sh cargo build --bin s3lite ${SMOKE_RELEASE:+--release};;
  clean) sm_cleanup;;
  core) scenario_core;; repl) scenario_repl;; pools) scenario_pools;; bitrot) scenario_bitrot;; restart) scenario_restart;; interop) scenario_interop;; mixed) scenario_mixed;;
  single) scenario_single;; tls) scenario_tls;; chunked) scenario_chunked;; erasure) scenario_erasure;; dist) scenario_dist;; stress) scenario_stress;; admin) scenario_admin;; adminsplit) scenario_adminsplit;;
  all2) scenario_core; scenario_repl; scenario_pools; scenario_bitrot; scenario_restart; scenario_interop;;
  all) scenario_single; scenario_chunked; scenario_tls; scenario_erasure; scenario_dist; scenario_stress; scenario_admin; scenario_adminsplit;;
  *) sed -n 2,9p "$0"; exit 2;;
esac
[ "${KEEP:-0}" = 1 ] || sm_cleanup
echo "RESULT: $([ $FAILED = 0 ] && echo ok || echo FAILURES)"
exit $FAILED
