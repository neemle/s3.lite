#!/usr/bin/env bash
# Tags of the published container image, one image:tag per line (the publish job of .github/workflows/ci.yml).
#   scripts/ci/image_tags.sh ghcr.io/<owner>/<repo>
# Reads GITHUB_SHA, GITHUB_REF_TYPE and GITHUB_REF_NAME. Every publish carries sha-<first 12 of the commit>; a v* tag adds the
# tag name (v1.2.3) and, when it is v<digit>..., the version without the v (1.2.3). A registry wants lower case and no slash.
set -euo pipefail
image="$(printf %s "${1:?usage: image_tags.sh <image>}" | tr '[:upper:]' '[:lower:]')"
sha="${GITHUB_SHA:?GITHUB_SHA is not set}"
echo "$image:sha-${sha:0:12}"
if [ "${GITHUB_REF_TYPE:-}" = tag ]; then
  tag="$(printf %s "${GITHUB_REF_NAME:?GITHUB_REF_NAME is not set}" | tr '/' '-')"
  echo "$image:$tag"
  case "$tag" in v[0-9]*) echo "$image:${tag#v}" ;; esac
fi
