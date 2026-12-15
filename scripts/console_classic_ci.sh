#!/usr/bin/env bash
# CI check of the Angular console in frontend-classic/ (for the nightly job): clean install, tests with the coverage gate of the
# adapter, production build (CSP-safe styles, base href /_console/), and a look at the result.
#   scripts/console_classic_ci.sh
# Needs Node 22.22.3 or later (Angular 22) and, for the install, npm 11 (npm 10 fails on this lock file): `npx npm@11` is used.
set -euo pipefail
cd "$(dirname "$0")/../frontend-classic"
npx --yes npm@11 ci --no-audit --no-fund
npm run test:coverage
npm run build
test -f dist/index.html
grep -q '<base href="/_console/"' dist/index.html
# The strict CSP of the console server forbids the inline onload handler that critical-CSS inlining adds.
if grep -q 'onload=' dist/index.html; then echo "index.html has an inline onload handler (inlineCritical must be false)" >&2; exit 1; fi
test -s dist/3rdpartylicenses.txt
echo "console ok"
