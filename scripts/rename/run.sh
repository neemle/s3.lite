#!/usr/bin/env bash
# The full naming codemod run on a clean checkout of main, with the wall-clock of every step.
#
#   S3LITE_REMOTE_NAME=rename scripts/rename/run.sh [--no-abbrev] [--no-tests] [--no-commit]
#
# Needs: a clean clone made with `git clone -c core.autocrlf=false` (files keep their line endings), a local Rust toolchain for the
# tool, python 3, and the build server of scripts/dkr.sh (all cargo runs of the workspace go through it, one at a time).
# Steps (the freeze window is the time from step 1 to the commit of step 9):
#   1  prepass     macros that stringify an identifier get explicit literal labels             (commit 1)
#   2  phase 0     the three naming lints to warn, file level allows stripped
#   3  oracle      cargo check --message-format=json: rustc lists every non conforming definition
#   4  rename      rename-tool run (+ overrides.toml, + abbreviations.toml)
#   5  check       cargo check --workspace --all-targets (must be green)
#   6  wire        rename-tool wire: effective serde names before / after, item by item
#   7  lints       the three lints to deny in [workspace.lints.rust], the old comment removed
#   8  test        cargo test --workspace on the server (Tier 1 golden tests, tests/no_legacy_names, ...)
#   9  commit      the renamed tree (commit 2)
set -euo pipefail
cd "$(dirname "$0")/../.."
export S3LITE_REMOTE_NAME="${S3LITE_REMOTE_NAME:?set S3LITE_REMOTE_NAME}"
ABBREV=1; TESTS=1; COMMIT=1
for a in "$@"; do case "$a" in --no-abbrev) ABBREV=0;; --no-tests) TESTS=0;; --no-commit) COMMIT=0;; *) echo "unknown flag $a" >&2; exit 2;; esac; done
W=scripts/rename/.work; mkdir -p $W
T=scripts/rename/target/release/rename-tool
START=$(date +%s); LAST=$START
lap() { local now; now=$(date +%s); printf '== %-10s %4ss (total %ss)\n' "$1" $((now-LAST)) $((now-START)) | tee -a $W/timing.txt; LAST=$now; }
: > $W/timing.txt
git diff --quiet && git diff --cached --quiet || { echo "working tree not clean" >&2; exit 1; }
OLD=$(mktemp -d); git archive HEAD | tar -x -C "$OLD"

cargo build --release --quiet --manifest-path scripts/rename/Cargo.toml; lap build-tool

$T prepass --root .; lap prepass
[ "$COMMIT" = 1 ] && { git add -A; git -c core.autocrlf=false commit -q -m "chore(rename): explicit literal labels for stringify!(\$name) macros (pre-pass of the naming codemod)" || true; }

python scripts/rename/phase0_lints.py warn; lap phase0
scripts/dkr.sh scripts/dk.sh cargo check --workspace --all-targets --message-format=json 2>$W/oracle.err \
  | grep -E '"code":"non_(snake_case|camel_case_types|upper_case_globals)"' | python scripts/rename/oracle_min.py > $W/oracle.tsv; lap oracle

rm -rf .rename-report
EXTRA=(); [ "$ABBREV" = 1 ] && EXTRA+=(--abbrev scripts/rename/abbreviations.toml)
$T run --root . --oracle $W/oracle.tsv --out .rename-report --overrides scripts/rename/overrides.toml "${EXTRA[@]}" | tail -16; lap rename

# the legacy name allowlist names a renamed field of the metric description goldens (the rule text itself must not carry the legacy words)
sed -i 's/## Namespace: (?:Cow/## namespace: (?:Cow/' arch/legacy_names_allowlist.txt
python scripts/rename/rename_py.py .rename-report/rename-map.tsv scripts/msgp_gen.py   # the generator prints Rust source with the old names
python scripts/rename/rename_json.py .rename-report/rename-map.tsv scripts/appstate/allowlist.json scripts/appstate/map.json   # statics of the globals census are found by name
sed -i 's/startswith(("global", "Global"))/startswith(("global", "Global", "GLOBAL_"))/' scripts/appstate/globals_census.py scripts/appstate/codemod.py   # `globalFoo` is now `GLOBAL_FOO`
scripts/dkr.sh scripts/dk.sh cargo check --workspace --all-targets --message-format=json 2>$W/check.err >$W/check.json || true
python scripts/rename/errs.py $W/check.json | head -20; lap check
python - <<'EOF'
import json,sys
n=0
for l in open('scripts/rename/.work/check.json',encoding='utf8',errors='replace'):
    if l.startswith('{') and '"level":"error"' in l: n+=1
sys.exit(1 if n else 0)
EOF

$T wire --old "$OLD" --new . --out .rename-report; lap wire

python scripts/rename/phase0_lints.py deny; lap lints
if [ "$TESTS" = 1 ]; then
  scripts/dkr.sh scripts/dk.sh cargo test --workspace --no-fail-fast 2>&1 | tee $W/test.log | grep -E '^test result: FAILED|^test .* FAILED|panicked at' | head -40 || true
  echo "tests passed: $(grep -c '^test .* ok$' $W/test.log), failed: $(grep -c '^test .* FAILED$' $W/test.log) (log: $W/test.log)"; lap test
fi
if [ "$COMMIT" = 1 ]; then
  git add -A; git -c core.autocrlf=false commit -q -m "refactor: native Rust names (rename codemod)"; lap commit
fi
rm -rf "$OLD"
cat $W/timing.txt
