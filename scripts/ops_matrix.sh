#!/usr/bin/env bash
# Run each operational case against the reference server and ours and diff the normalised outputs (DOS-83).
#   scripts/ops_matrix.sh [case-name ...]      (default: all)   needs the same prerequisites as ops_smoke.sh
cd "$(dirname "$0")/.."
OUT=.check/ops_out
U=(-e @P@ROOT_USER=opsroot -e @P@ROOT_PASSWORD=opsrootsecret)
norm() { # strip what legitimately differs between two runs / runtimes
  sed -E -e 's#https?://[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+#http://<ip>#g' -e 's#^Time: .*#Time: <t>#' -e 's#^DeploymentID: .*#DeploymentID: <id>#' \
    -e 's#^Version: .*#Version: <v>#' -e 's#\(\*errors.errorString\)|\(anyhow::Error\)#(<errtype>)#' -e 's#s3lite-ops-(ref|rust)-#s3lite-ops-X-#g' \
    -e 's#[0-9A-F]{16}#<id>#g' -e 's#"(time|deploymentid)":"[^"]*"#"\1":"<x>"#g' "$1" | grep -v '^ *[0-9]*: ' 
}
# @P@ is the variable prefix of the server a case runs against
declare -A CASES
CASES[basic]="${U[*]} -- server /data --address :9000"
CASES[four]="${U[*]} -- server /data/d{1...4} --address :9000"
CASES[legacyenv]="-e @P@ACCESS_KEY=opsroot -e @P@SECRET_KEY=opsrootsecret -- server /data"
CASES[volumes]="${U[*]} -e @P@VOLUMES=/data -- server"
CASES[quiet]="${U[*]} -- server /data --quiet"
CASES[json]="${U[*]} -- server /data --json"
CASES[anonymous]="${U[*]} -- server /data --anonymous"
CASES[addr]="${U[*]} -- server /data --address :9010"
names=("$@"); [ ${#names[@]} -eq 0 ] && names=(basic four legacyenv volumes quiet json anonymous)
for c in "${names[@]}"; do
  spec="${CASES[$c]}"; before="${spec%% -- *}"; after="${spec#* -- }"
  # ports other than 9000 need the probe to follow --address: only the default-port cases are probed over HTTP
  for kind in ref rust; do
    P=S3LITE_; [ $kind = ref ] && P=MINIO_
    # shellcheck disable=SC2086
    scripts/ops_smoke.sh case $kind $c ${before//@P@/$P} -- $after
  done
  for f in probe.txt log; do
    if diff <(norm $OUT/ref_$c.$f) <(norm $OUT/rust_$c.$f) >$OUT/diff_$c.$f 2>&1; then echo "  $c.$f: identical"; else echo "  $c.$f: DIFFERS ($(wc -l < $OUT/diff_$c.$f) lines, $OUT/diff_$c.$f)"; fi
  done
done
