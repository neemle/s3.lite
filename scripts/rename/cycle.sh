#!/usr/bin/env bash
# One iteration of the compile-fix loop: reset the tree (not scripts/rename), phase 0, run the tool, check on the build server.
#   scripts/rename/cycle.sh <tag>      writes scripts/rename/.work/chk-<tag>.json and prints the error summary
# Needs scripts/rename/.work/oracle.tsv (see scripts/rename/README spec) and the release build of the tool.
set -euo pipefail
cd "$(dirname "$0")/../.."
export S3LITE_REMOTE_NAME="${S3LITE_REMOTE_NAME:-rename2}"
TAG="${1:?tag}"
W=scripts/rename/.work
git checkout -q -- . ':(exclude)scripts/rename'
python scripts/rename/phase0_lints.py warn
rm -rf .rename-report
cargo build --release --quiet --manifest-path scripts/rename/Cargo.toml
scripts/rename/target/release/rename-tool run --root . --oracle $W/oracle.tsv --out .rename-report --overrides scripts/rename/overrides.toml ${ABBREV:+--abbrev scripts/rename/abbreviations.toml} 2>&1 | grep -E "^(phase|files|edits|total|oracle def|ambig|collision)" || true
# the legacy name allowlist names a renamed field of the metric description goldens (the rule text itself must not carry the legacy words)
sed -i 's/## Namespace: (?:Cow/## namespace: (?:Cow/' arch/legacy_names_allowlist.txt
scripts/dkr.sh scripts/dk.sh cargo check ${CHK:---workspace --all-targets} --keep-going --message-format=json 2>$W/chk-$TAG.err >$W/chk-$TAG.json || true
python scripts/rename/errs.py $W/chk-$TAG.json | cut -c1-200
