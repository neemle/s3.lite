#!/usr/bin/env bash
# Regenerates the policy-engine differential fixtures (DOS-83) from the real Go code.
#   scripts/go_policy/regen.sh            generate cases (gen_cases.py), run them through the Go driver
#   scripts/go_policy/regen.sh build      only build the Go driver
#   scripts/go_policy/regen.sh tables     regenerate the Rust name tables of src/domain/policy from the Go sources
# Needs Docker, the silo-gomod volume (module cache of go-src: github.com/pgsty/silo-pkg/v3) and
# golang:1.27.4. The driver is compiled inside the go-src module with an overlay, so it links exactly the
# policy / policy/condition / wildcard packages the Go server uses. Output: tests/fixtures/go_policy/.
set -euo pipefail
cd "$(dirname "$0")/../.."
export MSYS_NO_PATHCONV=1
W() { if command -v cygpath >/dev/null 2>&1; then cygpath -w "$1"; else echo "$1"; fi; }
ROOT="$PWD"
OUT="$ROOT/tests/fixtures/go_policy"
SCR="$ROOT/.check/policy_diff"
GOIMG=golang:1.27.4
mkdir -p "$OUT" "$SCR/out"
cat > "$SCR/ov.json" <<JSON
{"Replace":{"/src/zz/policydiff/main.go":"/gen/main.go"}}
JSON
GODOCK=(docker run --rm -i -v silo-gomod:/go/pkg/mod -v silo-gocache:/root/.cache/go-build
  -v "$(W "$ROOT/go-src"):/src:ro" -v "$(W "$ROOT/scripts/go_policy"):/gen:ro"
  -v "$(W "$SCR/ov.json"):/ov.json:ro" -v "$(W "$SCR/out"):/out"
  -e GOFLAGS=-mod=mod -e GOPROXY=off)

build_driver() {
  # zz_dump.go exports the unexported tables; it needs a writable copy of the module (GOMODCACHE cannot be overlaid).
  "${GODOCK[@]}" "$GOIMG" sh -c 'set -e
    cp -r /go/pkg/mod/github.com/pgsty/silo-pkg/v3@v3.16.1 /tmp/s3litepkg && chmod -R u+w /tmp/s3litepkg
    cp /gen/zz_dump.go /tmp/s3litepkg/policy/
    cp /src/go.mod /tmp/go.mod && cp /src/go.sum /tmp/go.sum
    echo "replace github.com/pgsty/silo-pkg/v3 => /tmp/s3litepkg" >> /tmp/go.mod
    cd /src && go build -modfile=/tmp/go.mod -overlay /ov.json -o /out/policydiff ./zz/policydiff'
}

run_cases() { # run_cases IN OUT
  "${GODOCK[@]}" -v "$(W "$(dirname "$1")"):/in:ro" "$GOIMG" sh -c "/out/policydiff < /in/$(basename "$1") > /out/$(basename "$2")"
  cp "$SCR/out/$(basename "$2")" "$2"
}

case "${1:-all}" in
  build) build_driver ;;
  all)
    build_driver
    echo '{"op":"static"}' > "$SCR/static_in.jsonl"
    run_cases "$SCR/static_in.jsonl" "$SCR/static.json"
    python "$(W "$ROOT/scripts/go_policy/gen_cases.py")" "$(W "$SCR/cases.jsonl")" "$(W "$SCR/static.json")"
    run_cases "$SCR/cases.jsonl" "$SCR/expected.jsonl"
    # the fixtures are stored zstd compressed (tests/policy_diff.rs reads *.zst)
    python "$(W "$ROOT/scripts/go_policy/zst.py")" "$(W "$SCR/cases.jsonl")" "$(W "$OUT/cases.jsonl.zst")"
    python "$(W "$ROOT/scripts/go_policy/zst.py")" "$(W "$SCR/expected.jsonl")" "$(W "$OUT/expected.jsonl.zst")"
    ;;
  tables)
    # regenerate the Rust name tables (src/domain/policy/{tables,constants_gen}.rs, condition/keynames_gen.rs)
    build_driver
    echo '{"op":"static"}' > "$SCR/static_in.jsonl"
    run_cases "$SCR/static_in.jsonl" "$SCR/static.json"
    docker run --rm -v silo-gomod:/go/pkg/mod:ro -v "$(W "$SCR"):/out" busybox sh -c 'rm -rf /out/s3lite_pkg_policy && mkdir -p /out/s3lite_pkg_policy && cp -r /go/pkg/mod/github.com/pgsty/silo-pkg/v3@v3.16.1/policy/. /out/s3lite_pkg_policy/'
    python "$(W "$ROOT/scripts/go_policy/gen_rust_tables.py")" "$(W "$SCR/s3lite_pkg_policy")" "$(W "$SCR/static.json")" "$(W "$ROOT/src/domain/policy")"
    ;;
esac
