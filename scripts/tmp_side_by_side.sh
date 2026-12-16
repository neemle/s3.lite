#!/usr/bin/env bash
# TEMPORARY (removed with the Python originals): runs globals_census.py / appstate_ratchet.py and tools/arch-gates over the
# same tree, as it is and broken, and demands the same exit code and output. Runs in the dev container.
set -uo pipefail
export LC_ALL=C.UTF-8 PYTHONDONTWRITEBYTECODE=1
T=/tmp/tree P=/tmp/pristine O=/tmp/out
mkdir -p "$T" "$O"
cd /work
for part in crates src tests examples scripts arch tools/arch-gates; do
  [ -e "$part" ] || continue
  mkdir -p "$T/$(dirname "$part")"; cp -r "$part" "$T/$part"
done
cp -r "$T" "$P"
cargo build --locked --release --manifest-path "$T/tools/arch-gates/Cargo.toml" || exit 1
BIN=$CARGO_TARGET_DIR/release/arch-gates
cd "$T"
CASES=0 BAD=0

restore() { local part; for part in crates arch scripts; do rm -rf "${T:?}/$part"; cp -r "$P/$part" "$T/$part"; done; }

# the appstate baseline as it was before a run
reset_baseline() { if [ -f "$O/a.json" ]; then cp "$O/a.json" arch/appstate_baseline.json; else rm -f arch/appstate_baseline.json; fi; }

# same <case> <expected exit> <gate> <arguments...>; {o} in an argument is a directory of that side
same() {
  local name=$1 want=$2 gate=$3 py rs a b side; shift 3
  if [ "$gate" = globals ]; then py=scripts/appstate/globals_census.py; else py=scripts/appstate_ratchet.py; fi
  for side in py rs; do rm -rf "$O/$side"; mkdir -p "$O/$side"; done
  rm -f "$O/a.json"; cp arch/appstate_baseline.json "$O/a.json" 2>/dev/null
  python3 "$py" "${@//\{o\}/$O/py}" >"$O/py.out" 2>"$O/py.err"; a=$?
  cp arch/appstate_baseline.json "$O/py/appstate.json" 2>/dev/null; reset_baseline
  "$BIN" "$gate" "${@//\{o\}/$O/rs}" >"$O/rs.out" 2>"$O/rs.err"; b=$?
  cp arch/appstate_baseline.json "$O/rs/appstate.json" 2>/dev/null; reset_baseline
  CASES=$((CASES + 1))
  sed -i "s|$O/py|$O/X|g" "$O/py.out"; sed -i "s|$O/rs|$O/X|g" "$O/rs.out"
  for side in py rs; do sed -i '/^ "note": /d' "$O/$side"/*.json 2>/dev/null; done
  if [ "$a" = "$want" ] && [ "$b" = "$want" ] && cmp -s "$O/py.out" "$O/rs.out" && diff -r "$O/py" "$O/rs" >/dev/null; then
    echo "same   $name: exit $a, $(wc -l <"$O/py.out") lines: $(tail -n 1 "$O/py.out" | cut -c1-150)"
  else
    BAD=$((BAD + 1)); echo "DIFFER $name: expected $want, python $a, rust $b"
    diff "$O/py.out" "$O/rs.out" | head -30; diff -r "$O/py" "$O/rs" | head -30
    tail -n 5 "$O/py.err" "$O/rs.err"
  fi
}
# error <case> <gate> <arguments...>: an input neither side can judge; both must fail
error() {
  local name=$1 gate=$2 py a b; shift 2
  if [ "$gate" = globals ]; then py=scripts/appstate/globals_census.py; else py=scripts/appstate_ratchet.py; fi
  python3 "$py" "$@" >"$O/py.out" 2>&1; a=$?
  "$BIN" "$gate" "$@" >"$O/rs.out" 2>&1; b=$?
  CASES=$((CASES + 1))
  if [ "$a" != 0 ] && [ "$b" != 0 ]; then echo "same   $name: both fail ($a, $b): $(tail -n 1 "$O/rs.out" | cut -c1-150)"
  else BAD=$((BAD + 1)); echo "DIFFER $name: python $a, rust $b"; fi
}

tree_cases() { # <tree name> <globals check exit> <appstate check exit> <appstate update exit>
  same "$1: census" 0 globals
  same "$1: census --json" 0 globals --json
  same "$1: census --csv" 0 globals --csv "{o}/census.csv"
  same "$1: census --check" "$2" globals --check
  same "$1: appstate check" "$3" appstate check
  same "$1: appstate report" 0 appstate report
  same "$1: appstate update" "$4" appstate update
  same "$1: appstate update --force" 0 appstate update --force
}

tree_cases "tree as it is" 0 0 0
echo '{"schema": "x", "history": [{"at": "a", "n": 1}], "statics": {"total": 9999, "by_file": {}}, "global_uses": {"total": 9999999, "by_file": {}}, "refs": {"total": 9999999, "by_file": {}}}' >"$O/high.json"
same "write-baseline" 0 globals --write-baseline --baseline "{o}/new.json"

# no allow-list: every allowed static is counted, so the scanner's whole result is compared
rm scripts/appstate/allowlist.json
tree_cases "no allow-list" 1 0 0
same "no allow-list: write-baseline" 0 globals --write-baseline --baseline "{o}/new.json"
same "no allow-list: refuses to raise" 1 globals --write-baseline
same "no allow-list: per file over a high total" 1 globals --check --baseline "$O/high.json"
restore

mkdir -p crates/s3lite-zzprobe/src
cat >crates/s3lite-zzprobe/src/zz_probe.rs <<'EOF'
/* outer /* nested static A: u8 */ still a comment "static B: u8 = 1;" */
const S: &str = r#"static C: AtomicBool = x; app()"#; const Q: char = '"'; const E: char = '\''; // app()
const U: &str = "é\"ü app()"; fn l<'a>(x: &'a str) { br"app()"; }
pub(crate) static globalProbe: Lazy<Arc<RwLock<Vec<fn() -> u8>>>> =
    Lazy::new(|| { Arc::new(RwLock::new(Vec::new())) });
static mut PROBE_FLAG: std::sync::atomic::AtomicBool = AtomicBool::new(false);
    static NESTED: AtomicBool = AtomicBool::new(false);
static TABLE: Lazy<Regex> = Lazy::new(x);
fn app() {} fn f(app: &AppState) { app(); globalProbe.read(); PROBE_FLAG.load(); app.iam.sys.x(); app.rt().y; app.cells.a(); let _: IAMSys; "NotificationSys"; }
fn g(s: &S) { s.batch.as_ref(); s.batch.cloned_at; s.slice::<T>(); }
use crate::{AppState,
    IAMSys};
#[cfg(test)]
static HIDDEN: AtomicBool = AtomicBool::new(false);
fn t() { app(); globalProbe.read(); }
EOF
printf 'static CRLF_STATIC: std::sync::Mutex<u8> =\r\n    Mutex::new(0);\r\nfn f(a: &AppState) {\xff CRLF_STATIC.lock(); }\r\n' >crates/s3lite-zzprobe/src/zz_probe_crlf.rs
tree_cases "new statics and uses" 1 1 0
echo '{"s3lite-zzprobe": {"app_state_type": 0, "owner_cells": 0}}' >arch/appstate_baseline.json
same "new uses: update refuses to raise" 1 appstate update
restore

sed -i 's|"allow": \[|"allow": [ {"reason": "gone", "files": {"crates/none.rs": ["NOTHING", "ALSO"]}},|' scripts/appstate/allowlist.json
tree_cases "stale allow entry" 1 0 0
same "stale allow entry: write-baseline" 1 globals --write-baseline
restore

same "no globals baseline" 1 globals --check --baseline "$O/absent.json"
for broken in '' 'not json' '[]' '{}' '{"statics": {"total": "0", "by_file": {}}}'; do
  printf '%s' "$broken" >arch/globals_baseline.json
  error "globals baseline '$broken'" globals --check
done
restore
for broken in '' 'not json' '[]' '{"s3lite-app": {"app_state_type": "99999"}}' '{"s3lite-app": []}'; do
  printf '%s' "$broken" >arch/appstate_baseline.json
  error "appstate baseline '$broken'" appstate check
done
restore
rm arch/appstate_baseline.json
same "no appstate baseline" 1 appstate check
restore
echo '{}' >arch/appstate_baseline.json
same "empty appstate baseline" 1 appstate
restore
echo 'not json' >scripts/appstate/allowlist.json
error "broken allow-list" globals --check
restore
echo 'not json' >scripts/appstate/map.json
error "broken map" globals --check
restore
error "unknown census argument" globals --frobnicate

echo "side by side: $CASES cases, $BAD differ"
[ "$BAD" = 0 ] && [ "$CASES" -gt 40 ]
