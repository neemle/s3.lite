#!/usr/bin/env bash
# Temporary: updates Cargo.lock for a patched crate in a container.
set -euo pipefail
git config --global --add safe.directory /w
mkdir -p /w/out
cd /w
cargo fetch
cp Cargo.lock /w/out/
git -C /w diff -- Cargo.lock
