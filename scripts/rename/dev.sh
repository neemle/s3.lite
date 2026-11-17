#!/usr/bin/env bash
# dev loop: reset the tracked files, apply phase 0, build + run the tool on the server copy, pull the result back.
set -euo pipefail
cd "$(dirname "$0")/../.."
export S3LITE_REMOTE_NAME="${S3LITE_REMOTE_NAME:-rename}"
git checkout -q -- .
python scripts/rename/phase0_lints.py warn
rm -rf .rename-report
scripts/dkr.sh bash -c 'scripts/dk.sh cargo build --release --manifest-path scripts/rename/Cargo.toml 2>&1 | grep -E "^(error|warning)" -A12 | head -80; scripts/dk.sh /cargo-target/rename/release/rename-tool run --root /work --oracle /work/scripts/rename/.work/oracle.tsv --out /work/.rename-report "$@"' -- "$@"
scripts/rename/pull.sh
