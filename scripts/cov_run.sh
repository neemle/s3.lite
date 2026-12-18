#!/usr/bin/env bash
# Per-crate coverage run (DOS-78, rulebook 702.1) with cargo-llvm-cov inside the silo-dev container.
#
#   scripts/cov_run.sh slice <crate> [opts] [-- <libtest filter/args>]   one future crate's modules as a slice crate
#   scripts/cov_run.sh pkg   <package> [opts]                            a workspace package (after the split)
#   scripts/cov_run.sh lib   <crate> --whole-crate [opts]                retired in W7 (the root package has no library)
#   scripts/cov_run.sh workspace <name> [opts]                           the unit (--lib) tests of the whole workspace in ONE run, one export
#                                                                        .check/cov/<name>.summary.json for every crate; no ratchet here (CI checks each
#                                                                        crate's baseline from it: scripts/ci/cov_check.py; s3lite-testkit needs its own pkg run)
# <crate> is an entry of arch/coverage/crate_map.toml (s3lite-sio, ...).  Options:
#   --update          write/lower arch/coverage/<crate>.json from this run (cov_ratchet.py update)
#   --no-ratchet      only measure, skip `cov_ratchet.py check`
#   --keep            keep the llvm-cov target dir (default: removed after every run, also on failure)
#   --unit            pkg mode: unit tests only (`--lib`); default: unit + integration tests
#   --html            also write an HTML report to .check/cov/<crate>/html
#   --lcov            also write .check/cov/<crate>.lcov (per-line, per-function and per-branch hits) from the same test run
#   --min-free-gb N   refuse to start when host C: has less free space (default 6; lib mode 14)
# Environment: CARGO_BUILD_JOBS (default 3), SILO_TARGET_VOL (default silo-target; the llvm-cov target dir is
# /cargo-target/llvm-cov-<crate> INSIDE that volume, never a new volume; COV_TARGET=<dir> shares one target between runs, then
# pass --keep and remove it yourself), COV_BRANCH=1 (branch coverage: stable rustc has it behind -Zcoverage-options=branch, which
# RUSTC_BOOTSTRAP=1 unlocks, so no nightly toolchain is needed), PYTHON.
# Outputs: .check/cov/<crate>.summary.json (cargo llvm-cov --json --summary-only), slice sources in
# .check/cov/slice/<crate>/.  Exit code: build/test failure or ratchet failure.
set -euo pipefail
cd "$(dirname "$0")/.."

export MSYS_NO_PATHCONV=1  # git-bash must not rewrite /work/... arguments
PY="${PYTHON:-python}"; command -v "$PY" >/dev/null 2>&1 || PY=python3
MODE="${1:-}"; NAME="${2:-}"
if [[ -z "$MODE" || -z "$NAME" || "$MODE" == -* ]]; then sed -n "2,25p" "$0"; exit 2; fi
shift 2
UPDATE=0; RATCHET=1; KEEP=0; UNIT=0; HTML=0; LCOV=0; WHOLE=0; MINFREE=""; TESTARGS=()
while [[ $# -gt 0 ]]; do
  case "$1" in
    --update) UPDATE=1 ;;
    --no-ratchet) RATCHET=0 ;;
    --keep) KEEP=1 ;;
    --unit) UNIT=1 ;;
    --html) HTML=1 ;;
    --lcov) LCOV=1 ;;
    --whole-crate) WHOLE=1 ;;
    --min-free-gb) MINFREE="$2"; shift ;;
    --) shift; TESTARGS=("$@"); break ;;
    *) echo "cov_run: unknown option $1" >&2; exit 2 ;;
  esac
  shift
done

COV_TARGET="${COV_TARGET:-/cargo-target/llvm-cov-${NAME}}"
OUT=.check/cov
mkdir -p "$OUT"
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-3}"

free_gb() { df -Pk . | awk 'NR==2{printf "%d", $4/1048576}'; }
need="${MINFREE:-6}"; [[ "$MODE" == lib && -z "$MINFREE" ]] && need=14
have="$(free_gb)"
echo "cov_run: host free ${have} GB (need ${need} GB), jobs ${CARGO_BUILD_JOBS}, target ${COV_TARGET} in volume ${SILO_TARGET_VOL:-silo-target}"
if (( have < need )); then echo "cov_run: not enough free disk, aborting" >&2; exit 3; fi

# cargo llvm-cov flags. Test files are excluded from the report; inline #[cfg(test)] modules are counted by llvm-cov
# (see cov_ratchet.py: exempt files / inline_test_modules ratchet).
IGNORE='(^|/)(tests|benches|examples|testkit)/|(^|/)tests?\.rs$|_tests?\.rs$|_tests?/'
JSON="$OUT/$NAME.summary.json"
COVFLAGS=(--json --summary-only --output-path "/work/$JSON" --ignore-filename-regex "$IGNORE")
CARGO=(cargo llvm-cov)
BOOTSTRAP=()
if [[ "${COV_BRANCH:-0}" == 1 ]]; then CARGO=(cargo llvm-cov --branch); BOOTSTRAP=(RUSTC_BOOTSTRAP=1); fi

case "$MODE" in
  slice)
    "$PY" scripts/cov_slice.py "$NAME" --out "$OUT/slice/$NAME" --src-root /work
    WORKDIR="/work/$OUT/slice/$NAME"; SEL=(--lib) ;;
  pkg)
    WORKDIR=/work; SEL=(-p "$NAME"); [[ $UNIT == 1 ]] && SEL+=(--lib) ;;
  workspace)
    [[ $UPDATE == 1 ]] && { echo "cov_run: workspace mode never writes a baseline (a baseline is one crate's own run: pkg <crate> --update)" >&2; exit 2; }
    RATCHET=0; WORKDIR=/work; SEL=(--workspace --lib) ;;
  lib)
    # Since W7 the root package s3lite is a binary-only composition root (no lib target): every crate is a workspace package.
    echo "cov_run: lib mode is gone (the root package has no library); use 'pkg <package>' for a workspace crate" >&2; exit 2
    WORKDIR=/work; SEL=(--lib)
    FILTER="$("$PY" - "$NAME" <<'EOF'
import sys; sys.path.insert(0, "scripts")
import cov_lib
print(cov_lib.CrateMap.load().crates.get(sys.argv[1], {}).get("test_filter", ""))
EOF
)"
    [[ -n "$FILTER" && ${#TESTARGS[@]} -eq 0 ]] && TESTARGS=("$FILTER") ;;
  *) echo "cov_run: mode must be slice|pkg|workspace|lib" >&2; exit 2 ;;
esac
LCOV_CMD=""
REPORT_SEL=(); [[ "$MODE" == pkg ]] && REPORT_SEL=(-p "$NAME")  # report alone ignores every workspace crate
if [[ $LCOV == 1 ]]; then LCOV_CMD="${CARGO[*]} report ${REPORT_SEL[*]} --lcov --output-path /work/$OUT/$NAME.lcov --ignore-filename-regex '$IGNORE' && ${CARGO[*]} report -p s3lite-v1-meta -p s3lite-xl-storage -p s3lite-ports -p s3lite-types --json --output-path /work/$OUT/$NAME.full.json --ignore-filename-regex '$IGNORE'"; fi
if [[ $HTML == 1 ]]; then COVFLAGS=(--html --output-dir "/work/$OUT/$NAME/html" --ignore-filename-regex "$IGNORE"); fi

cleanup() {
  [[ $KEEP == 1 ]] && { echo "cov_run: keeping $COV_TARGET (--keep)"; return 0; }
  scripts/dk.sh sh -c "rm -rf $COV_TARGET; ls -d $COV_TARGET 2>/dev/null || echo 'cov_run: $COV_TARGET removed'" || true
}
trap cleanup EXIT

# Inside the container: print the peak target size, then remove the dir (also when cargo fails).
INNER='wd=$1; shift; trap "du -sh $CARGO_TARGET_DIR 2>/dev/null | sed s/^/cov_run:\ peak\ llvm-cov\ target\ /; [ -n \"$KEEP_TARGET\" ] || rm -rf $CARGO_TARGET_DIR" EXIT INT TERM; cd "$wd"; "$@"; code=$?; if [ $code = 0 ] && [ -n "$LCOV_CMD" ]; then eval "$LCOV_CMD"; code=$?; fi; exit $code'
set +e
scripts/dk.sh env LCOV_CMD="$LCOV_CMD" KEEP_TARGET="$([[ $KEEP == 1 ]] && echo 1)" ${BOOTSTRAP[@]+"${BOOTSTRAP[@]}"} CARGO_TARGET_DIR="$COV_TARGET" CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 \
  CARGO_TERM_COLOR=never sh -c "$INNER" sh "$WORKDIR" "${CARGO[@]}" "${SEL[@]}" "${COVFLAGS[@]}" ${TESTARGS[@]+-- "${TESTARGS[@]}"}
rc=$?
set -e
if (( rc != 0 )); then echo "cov_run: cargo llvm-cov failed (exit $rc)" >&2; exit "$rc"; fi
echo "cov_run: wrote $JSON"

[[ $HTML == 1 ]] && { echo "cov_run: html report in $OUT/$NAME/html (summary JSON skipped)"; exit 0; }
if [[ $UPDATE == 1 ]]; then
  "$PY" scripts/cov_ratchet.py update "$JSON" --crate "$NAME" --mode "$MODE" --tool "cargo-llvm-cov 0.9.1 (stable)"
elif [[ $RATCHET == 1 ]]; then
  "$PY" scripts/cov_ratchet.py check "$JSON" --crate "$NAME" --allow-missing
fi
