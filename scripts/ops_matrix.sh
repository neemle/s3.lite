#!/usr/bin/env bash
# Run each operational case against the Go oracle and the Rust binary and diff the normalised outputs (DOS-83).
#   scripts/ops_matrix.sh [case-name ...]      (default: all)   needs the same prerequisites as ops_smoke.sh
cd "$(dirname "$0")/.."
OUT=.check/ops_out
U=(-e MINIO_ROOT_USER=opsroot -e MINIO_ROOT_PASSWORD=opsrootsecret)
norm() { # strip what legitimately differs between two runs / runtimes
  sed -E -e 's#https?://[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+#http://<ip>#g' -e 's#^Time: .*#Time: <t>#' -e 's#^DeploymentID: .*#DeploymentID: <id>#' \
    -e 's#^Version: .*#Version: <v>#' -e 's#\(\*errors.errorString\)|\(anyhow::Error\)#(<errtype>)#' -e 's#s3lite-ops-(go|rust)-#s3lite-ops-X-#g' \
    -e 's#[0-9A-F]{16}#<id>#g' -e 's#"(time|deploymentid)":"[^"]*"#"\1":"<x>"#g' "$1" | grep -v '^ *[0-9]*: ' 
}
declare -A CASES
CASES[basic]="${U[*]} -- server /data --address :9000 --console-address :9001"
CASES[four]="${U[*]} -- server /data/d{1...4} --address :9000 --console-address :9001"
CASES[legacyenv]="-e MINIO_ACCESS_KEY=opsroot -e MINIO_SECRET_KEY=opsrootsecret -- server /data --console-address :9001"
CASES[volumes]="${U[*]} -e MINIO_VOLUMES=/data -e MINIO_CONSOLE_ADDRESS=:9001 -- server"
CASES[quiet]="${U[*]} -- server /data --quiet --console-address :9001"
CASES[json]="${U[*]} -- server /data --json --console-address :9001"
CASES[anonymous]="${U[*]} -- server /data --anonymous --console-address :9001"
CASES[noconsole]="${U[*]} -e MINIO_BROWSER=off -- server /data"
CASES[addr]="${U[*]} -- server /data --address :9010 --console-address :9011"
names=("$@"); [ ${#names[@]} -eq 0 ] && names=(basic four legacyenv volumes quiet json anonymous noconsole)
for c in "${names[@]}"; do
  spec="${CASES[$c]}"; before="${spec%% -- *}"; after="${spec#* -- }"
  # ports other than 9000 need the probe to follow --address: only the default-port cases are probed over HTTP
  for kind in go rust; do
    # shellcheck disable=SC2086
    scripts/ops_smoke.sh case $kind $c $before -- $after
  done
  for f in probe.txt log; do
    if diff <(norm $OUT/go_$c.$f) <(norm $OUT/rust_$c.$f) >$OUT/diff_$c.$f 2>&1; then echo "  $c.$f: identical"; else echo "  $c.$f: DIFFERS ($(wc -l < $OUT/diff_$c.$f) lines, $OUT/diff_$c.$f)"; fi
  done
done
