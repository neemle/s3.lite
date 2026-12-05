#!/usr/bin/env bash
# CI: the dev container runs as root, so what it writes into the checkout (.check, ...) is root-owned and the next
# actions/checkout of a self-hosted runner could not clean it. Hand the checkout back to the runner user.
set -euo pipefail
cd "$(dirname "$0")/../.."
image="${S3LITE_DEV_IMAGE:-silo-dev}"
docker image inspect "$image" >/dev/null 2>&1 || image=alpine
docker run --rm -v "$PWD:/w" "$image" chown -R "$(id -u):$(id -g)" /w
