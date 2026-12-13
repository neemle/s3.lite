#!/usr/bin/env bash
# CI (DOS-295): builds the two programs of the compat bed that this repository does not hold, the original server and its admin
# client, from their upstream source repositories at pinned commits:
#   scripts/ci/build_original.sh <out-dir>     writes <out-dir>/server and <out-dir>/mc
# Environment (all required, the pins live in .github/workflows/ci.yml):
#   ORIGINAL_SERVER_REPO ORIGINAL_SERVER_COMMIT ORIGINAL_CLIENT_REPO ORIGINAL_CLIENT_COMMIT   full commit SHAs
#   ORIGINAL_GO_VERSION    the Go toolchain of the build; any go >= 1.21 on PATH fetches it
#   ORIGINAL_GO_TOOLCHAIN_SUM  go.sum checksum (h1:) of golang.org/toolchain for that version on linux-amd64
#   ORIGINAL_GOAMD64       the amd64 level of the binaries; the target is always linux/amd64
# Sources go to a temporary directory and are removed; neither they nor the binaries belong into this repository. Modules are
# checked against the go.sum of each source and the public checksum database; go.mod and go.sum are read only.
set -euo pipefail
: "${ORIGINAL_SERVER_REPO:?}" "${ORIGINAL_SERVER_COMMIT:?}" "${ORIGINAL_CLIENT_REPO:?}" "${ORIGINAL_CLIENT_COMMIT:?}" "${ORIGINAL_GO_VERSION:?}" "${ORIGINAL_GO_TOOLCHAIN_SUM:?}" "${ORIGINAL_GOAMD64:?}"
out="${1:?usage: build_original.sh <out-dir>}"
mkdir -p "$out"
out="$(cd "$out" && pwd)"

# nothing of the machine's Go settings takes part: no env file, a fixed target, the module proxy and checksum database
export GOENV=off GOTOOLCHAIN=local GOFLAGS= GOEXPERIMENT= GOPROXY=https://proxy.golang.org GOSUMDB=sum.golang.org CGO_ENABLED=0
export GONOSUMDB= GONOPROXY= GOPRIVATE= GOINSECURE=
export GOOS=linux GOARCH=amd64 GOAMD64="$ORIGINAL_GOAMD64"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# the pinned toolchain: fetched as a module (checked against the checksum database) and accepted only with the pinned checksum
module="golang.org/toolchain@v0.0.1-go$ORIGINAL_GO_VERSION.linux-amd64"
sum="$(cd "$work" && go mod download -json "$module" | sed -n 's/^[[:space:]]*"Sum": "\(.*\)",$/\1/p')"
[ "$sum" = "$ORIGINAL_GO_TOOLCHAIN_SUM" ] || { echo "$module has checksum '$sum', pinned is $ORIGINAL_GO_TOOLCHAIN_SUM" >&2; exit 1; }
export GOTOOLCHAIN="go$ORIGINAL_GO_VERSION" GOFLAGS=-mod=readonly
[ "$(go env GOVERSION)" = "go$ORIGINAL_GO_VERSION" ] || { echo "Go is $(go env GOVERSION), pinned is go$ORIGINAL_GO_VERSION" >&2; exit 1; }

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
