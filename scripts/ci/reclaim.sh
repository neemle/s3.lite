#!/usr/bin/env bash
# CI: the dev container runs as root, so what it writes into the checkout (.check, ...) is root-owned and the next
# actions/checkout of a self-hosted runner could not clean it. Hand the checkout back to the runner user.
set -euo pipefail
cd "$(dirname "$0")/../.."
image="${S3LITE_DEV_IMAGE:-silo-dev}"
# the fallback is pinned by digest (tag 3.24 as pushed 2026-11-08)
docker image inspect "$image" >/dev/null 2>&1 || image=alpine:3.24@sha256:f59abe656b692d901e184be3445e084786602108599d2a51d229c0f5a48c71bf
docker run --rm -v "$PWD:/w" "$image" chown -R "$(id -u):$(id -g)" /w
