#!/usr/bin/env bash
# Temporary: resolves the lock-file updates in containers.
set -euo pipefail
git config --global --add safe.directory /w
mkdir -p /w/out
case "$1" in
npm)
    cd /w/frontend-classic
    export npm_config_ignore_scripts=true npm_config_audit=false npm_config_fund=false
    npx --yes npm@11.21.2 update css-what --package-lock-only
    cp package-lock.json /w/out/
    npx --yes npm@11.21.2 audit || true
    ;;
cargo)
    cd /w
    cargo update -p curve25519-dalek@5.0.0 --precise 5.1.0
    cargo update -p p521@0.14.0 --precise 0.14.1
    cargo update -p pin-project-lite@0.2.17 --precise 0.2.19
    cp Cargo.lock /w/out/
    ;;
esac
git -C /w diff --stat
git -C /w diff
