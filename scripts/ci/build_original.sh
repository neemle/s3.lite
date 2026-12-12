#!/usr/bin/env bash
# CI (DOS-295): builds the two programs of the compat bed that this repository does not hold, the original server and its admin
# client, from their upstream source repositories at pinned commits:
#   scripts/ci/build_original.sh <out-dir>     writes <out-dir>/server and <out-dir>/mc
# Environment (all required, the pins live in .github/workflows/ci.yml):
#   ORIGINAL_SERVER_REPO ORIGINAL_SERVER_COMMIT ORIGINAL_CLIENT_REPO ORIGINAL_CLIENT_COMMIT   full commit SHAs
#   ORIGINAL_GO_VERSION    the Go toolchain that must be the one on PATH
# Sources go to a temporary directory and are removed; neither they nor the binaries belong into this repository. Modules are
# checked against the go.sum of each source and the public checksum database; go.mod and go.sum are read only.
set -euo pipefail
: "${ORIGINAL_SERVER_REPO:?}" "${ORIGINAL_SERVER_COMMIT:?}" "${ORIGINAL_CLIENT_REPO:?}" "${ORIGINAL_CLIENT_COMMIT:?}" "${ORIGINAL_GO_VERSION:?}"
out="${1:?usage: build_original.sh <out-dir>}"
mkdir -p "$out"
out="$(cd "$out" && pwd)"

export GOTOOLCHAIN=local GOFLAGS=-mod=readonly GOPROXY=https://proxy.golang.org GOSUMDB=sum.golang.org CGO_ENABLED=0
export GONOSUMDB= GONOPROXY= GOPRIVATE= GOINSECURE=
[ "$(go env GOVERSION)" = "go$ORIGINAL_GO_VERSION" ] || { echo "Go is $(go env GOVERSION), pinned is go$ORIGINAL_GO_VERSION" >&2; exit 1; }

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

build() { # <repository> <commit> <output name>
  local repo="$1" commit="$2" name="$3" src="$work/$3"
  [[ "$commit" =~ ^[0-9a-f]{40}$ ]] || { echo "$name: not a full commit SHA: $commit" >&2; exit 1; }
  git init -q "$src"
  git -C "$src" fetch -q --depth 1 "$repo" "$commit"
  git -C "$src" checkout -q --detach FETCH_HEAD
  [ "$(git -C "$src" rev-parse HEAD)" = "$commit" ] || { echo "$name: fetched $(git -C "$src" rev-parse HEAD), pinned $commit" >&2; exit 1; }
  (cd "$src" && go build -trimpath -o "$out/$name" .)
  sha256sum "$out/$name"
}

build "$ORIGINAL_SERVER_REPO" "$ORIGINAL_SERVER_COMMIT" server
build "$ORIGINAL_CLIENT_REPO" "$ORIGINAL_CLIENT_COMMIT" mc
