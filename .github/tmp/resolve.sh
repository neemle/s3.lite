#!/usr/bin/env bash
# Temporary: resolves the dependency changes of frontend-classic/ in a container and runs its checks.
set -euo pipefail
variant="$1"
git config --global --add safe.directory /w
export CI=true NG_CLI_ANALYTICS=false NG_DISABLE_VERSION_CHECK=1
export npm_config_ignore_scripts=true npm_config_audit=false npm_config_fund=false
before=2026-11-30T23:00:00Z
mkdir -p /w/out
cd /w/frontend-classic
node --version
case "$variant" in
overrides)
    npm pkg set 'overrides.glob=^14.0.6' 'overrides.minimatch=^11.0.10'
    npx --yes npm@11.21.2 update cross-spawn tar glob minimatch --package-lock-only --before="$before"
    ;;
angular22)
    export npm_config_before="$before"
    npx --yes npm@11.21.2 ci
    npx ng update @angular/core@22.3.0 @angular/cli@22.3.0 @angular/cdk@22.3.0 @angular/material@22.3.0 --allow-dirty
    unset npm_config_before
    ;;
esac
cp package.json package-lock.json /w/out/
git -C /w diff --stat
git -C /w diff -- . ':!frontend-classic/package-lock.json' > /w/out/source.diff
npx --yes npm@11.21.2 audit || true
if ! bash ../scripts/console_classic_ci.sh; then
    echo "RESULT $variant: console check FAILED"
    exit 1
fi
if [ "$variant" = overrides ]; then
    node -e '
      const assert = require("assert");
      const walk = require("ignore-walk").sync({ path: ".", ignoreFiles: [".gitignore"] });
      assert(walk.includes("package.json") && !walk.some((f) => f.startsWith("dist/")));
      const { DelegatedRole } = require("@tufjs/models");
      const role = new DelegatedRole({ name: "r", keyIDs: [], threshold: 1, terminating: false, paths: ["a/*.tgz"] });
      assert(role.isDelegatedPath("a/x.tgz") && !role.isDelegatedPath("b/x.tgz"));
      assert(require("glob").globSync("src/**/*.ts").length > 0);
      const cacache = require("cacache");
      cacache.put("/tmp/c", "k", "v").then(() => cacache.ls("/tmp/c")).then((all) => { assert(all.k); return cacache.verify("/tmp/c"); })
        .then(() => cacache.rm.all("/tmp/c")).then(() => console.log("smoke ok"));
    '
fi
echo "RESULT $variant: console check ok"
