#!/usr/bin/env bash
# CI: a GitHub-hosted runner starts with little free disk; the workspace builds need tens of GB (the instrumented coverage
# build the most). Remove toolchains of the runner image that nothing here uses. A self-hosted runner is left alone.
set -euo pipefail
if [ "${RUNNER_ENVIRONMENT:-}" = github-hosted ]; then
  sudo rm -rf /usr/share/dotnet /usr/local/lib/android /opt/ghc /opt/hostedtoolcache/CodeQL /usr/local/share/boost || true
fi
df -h / "${RUNNER_TEMP:-/tmp}" 2>/dev/null || true
