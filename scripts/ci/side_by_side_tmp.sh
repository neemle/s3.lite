#!/usr/bin/env bash
# TEMPORARY (DOS-318): the Python originals beside their shell replacements on the same tree and the same input, on good and on
# deliberately broken input. Removed together with the originals.   side_by_side_tmp.sh sources | clippy <clippy.json>
set -uo pipefail
export LC_ALL=C
cd "$(dirname "$0")/../.."
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
status=0

# same <label> <wanted exit code> <old command line> <new command line>
same() {
  local label=$1 want=$2 old new
  eval "$3" >"$work/old.txt" 2>&1; old=$?
  eval "$4" >"$work/new.txt" 2>&1; new=$?
  if [ "$old" = "$want" ] && [ "$new" = "$want" ] && diff "$work/old.txt" "$work/new.txt" >"$work/diff.txt"; then
    echo "SAME  $label: exit $new, $(wc -l <"$work/new.txt") line(s), last: $(tail -n 1 "$work/new.txt" | cut -c1-200)"
  else
    echo "DIFF  $label: wanted exit $want, python $old, shell $new"
    diff "$work/old.txt" "$work/new.txt" | head -40
    status=1
  fi
}
# written <label> <baseline file> <old update> <new update>: what each writes into the baseline
written() {
  eval "$3" >/dev/null 2>&1; cp "$2" "$work/old.json"; git checkout -q -- "$2"
  eval "$4" >/dev/null 2>&1; cp "$2" "$work/new.json"; git checkout -q -- "$2"
  if cmp -s "$work/old.json" "$work/new.json"; then echo "SAME  $1: $(wc -c <"$work/new.json") bytes"; else
    echo "DIFF  $1"; diff "$work/old.json" "$work/new.json" | head -20; status=1; fi
}

case $1 in
  sources)
    same "file size, tree" 0 'python3 scripts/file_size_ratchet.py check' 'scripts/file_size_ratchet.sh check'
    same "file size, report" 0 'python3 scripts/file_size_ratchet.py report | sort' 'scripts/file_size_ratchet.sh report | sort'
    written "file size, baseline written" arch/file_size_baseline.json \
      'python3 scripts/file_size_ratchet.py update --force' 'scripts/file_size_ratchet.sh update --force'
    same "glob imports, tree" 0 'python3 scripts/glob_import_ratchet.py check' 'scripts/glob_import_ratchet.sh check'
    same "glob imports, report" 0 'python3 scripts/glob_import_ratchet.py report' 'scripts/glob_import_ratchet.sh report'
    written "glob imports, baseline written" arch/glob_import_baseline.json \
      'python3 scripts/glob_import_ratchet.py update --force' 'scripts/glob_import_ratchet.sh update --force'
    broken=crates/s3lite-types/src/zz_side_by_side.rs
    awk 'BEGIN { for (i = 1; i <= 301; i++) print "// x" }' >"$broken"
    same "file size, BROKEN tree" 1 'python3 scripts/file_size_ratchet.py check' 'scripts/file_size_ratchet.sh check'
    same "file size, BROKEN tree, update refused" 1 'python3 scripts/file_size_ratchet.py update' 'scripts/file_size_ratchet.sh update'
    awk 'BEGIN { for (i = 1; i <= 100; i++) print "use a::*;\npub use b::*;" }' >"$broken"
    same "glob imports, BROKEN tree" 1 'python3 scripts/glob_import_ratchet.py check' 'scripts/glob_import_ratchet.sh check'
    rm -f "$broken"

    # main-compare: logs that end with the list of failed targets cargo prints
    one() {
      printf '     Running unittests src/lib.rs (/cargo-target/debug/deps/%s-0123456789abcdef)\ntest a::ok ... ok\ntest a::broken ... FAILED\n\nfailures:\n\n' "$1"
      printf -- "---- a::broken stdout ----\n\nthread 'a::broken' (%s) panicked at src/a.rs:7:5:\n%s at 2026-01-02T03:04:05Z .tmpAb12Cd\n\n\n" "$2" "$3"
      printf 'failures:\n    a::broken\n\ntest result: FAILED. 1 passed; 1 failed; 0 ignored\n\nerror: test failed, to rerun pass `-p x --lib`\n'
    }
    list='error: 2 targets failed:\n    `-p one --lib`\n    `-p two --lib`\n'
    { one one 1 boom; one two 2 boom; printf "$list"; } >"$work/branch.log"
    { one one 99 boom; one two 3 boom; printf "$list"; } >"$work/main.log"
    { one one 99 boom; one two 3 other; } >"$work/other.log"
    py='python3 scripts/ci/main_compare.py'; sh='scripts/ci/main_compare.sh'
    same "main-compare, failing tests" 0 "$py failed '$work/branch.log'" "$sh failed '$work/branch.log'"
    same "main-compare, pre-existing" 0 "$py compare '$work/branch.log' '$work/main.log'" "$sh compare '$work/branch.log' '$work/main.log'"
    same "main-compare, BROKEN: another failure" 1 "$py compare '$work/branch.log' '$work/other.log'" "$sh compare '$work/branch.log' '$work/other.log'"
    { one one 1 boom; one two 2 boom; printf 'error: could not compile `x`\n'; printf "$list"; } >"$work/build.log"
    same "main-compare, BROKEN: build error beside it" 1 "$py compare '$work/build.log' '$work/main.log'" "$sh compare '$work/build.log' '$work/main.log'"
    # the one intended difference (open review point of DOS-295): a branch log cut off before cargo's list is refused now
    one one 1 boom >"$work/cut.log"
    $py compare "$work/cut.log" "$work/main.log" >/dev/null 2>&1; old=$?
    $sh compare "$work/cut.log" "$work/main.log" >/dev/null 2>&1; new=$?
    echo "STRICTER main-compare, cut-off log: python exit $old (accepts), shell exit $new (refuses)"
    [ "$old" = 0 ] && [ "$new" = 1 ] || status=1
    ;;
  clippy)
    input=$2
    same "clippy, real run" 0 "python3 scripts/clippy_ratchet.py '$input'" "scripts/clippy_ratchet.sh '$input'"
    written "clippy, baseline written" arch/clippy_baseline.json \
      "python3 scripts/clippy_ratchet.py '$input' --write-baseline" "scripts/clippy_ratchet.sh '$input' --write-baseline"
    { cat "$input"; for i in $(seq 1 3); do
        printf '{"reason":"compiler-message","message":{"code":{"code":"clippy::too_many_lines"},"spans":[{"is_primary":true,"file_name":"src/zz/a.rs","line_start":%s,"column_start":1}]}}\n' "$i"
      done; } >"$work/broken.json"
    same "clippy, BROKEN input" 1 "python3 scripts/clippy_ratchet.py '$work/broken.json'" "scripts/clippy_ratchet.sh '$work/broken.json'"
    same "clippy, BROKEN input, baseline refused" 1 "python3 scripts/clippy_ratchet.py '$work/broken.json' --write-baseline | head -1" \
      "scripts/clippy_ratchet.sh '$work/broken.json' --write-baseline | head -1"
    ;;
esac
exit $status
