#!/usr/bin/env bash
# Temporary: normalises the lock file of frontend-classic/ with npm 11 in a container and runs its checks.
set -euo pipefail
git config --global --add safe.directory /w
export CI=true NG_CLI_ANALYTICS=false
export npm_config_ignore_scripts=true npm_config_audit=false npm_config_fund=false
mkdir -p /w/out
cd /w/frontend-classic
node --version
npx --yes npm@11.21.2 install --package-lock-only --before=2026-11-30T23:00:00Z
cp package.json package-lock.json /w/out/
git -C /w diff --stat
npx --yes npm@11.21.2 audit || true
bash ../scripts/console_classic_ci.sh
echo "RESULT final: console check ok"
