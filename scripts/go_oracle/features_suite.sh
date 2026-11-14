#!/usr/bin/env bash
# Feature parity suite (DOS-83): tiering, bucket/site replication, event notifications, batch jobs, LDAP/OpenID, KES.
# For every feature the Go oracle creates the state on a volume, then Go (baseline), Rust and finally Go again (after Rust
# touched the volume) run the same checks on copies of that volume; the JSON records are diffed.
#   features_suite.sh build-admin          build .check/go_bin/feat-admin (madmin client) from go-src through the overlay
#   features_suite.sh <feature> [phase...] feature = tier | repl | site | events | batch | ldap | oidc | kes ; phases: gen go rust gorust
# Results: .check/feat_out/<feature>/<phase>.json  (+ <feature>.diff.txt)
# Needs: Go binary .check/go_bin/silo-go, images silo-dev / s3lite-oracle-py, the Rust binary in volume silo-target-feat
# (CARGO_BUILD_JOBS=3 SILO_TARGET_VOL=silo-target-feat scripts/dk.sh cargo build --bin s3lite).
set -uo pipefail
. "$(dirname "$0")/features_lib.sh"
if [ "${1:-}" = build-admin ]; then
  docker run --rm -v "$(p go-src):/src:ro" -v "$(p scripts/go_oracle):/oracle:ro" -v "$(p .check/go_bin):/out" -v silo-gomod:/go/pkg/mod -v silo-gocache:/root/.cache/go-build \
    -e CGO_ENABLED=0 -e GOOS=linux -e GOARCH=amd64 -e GOFLAGS=-buildvcs=false -w /src golang:1.27.4 go build -trimpath -overlay /oracle/go/overlay.json -o /out/feat-admin ./cmd/featadmin
  exit $?
fi

FEATURE="${1:-}"; shift || true
PHASES="${*:-gen go rust gorust}"
F="$OUT/$FEATURE"; mkdir -p "$F"
SCRIPT="scripts/go_oracle/features/$FEATURE.sh"
[ -f "$SCRIPT" ] || { sed -n 2,9p "$0"; echo "no feature script $SCRIPT"; exit 2; }
# shellcheck source=/dev/null
. "$SCRIPT"
