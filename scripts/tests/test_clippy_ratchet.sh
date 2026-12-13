#!/usr/bin/env bash
# scripts/clippy_ratchet.sh over hand-made clippy messages.
. "$(dirname "$0")/lib.sh"
export CLIPPY_BASELINE="$TMP/baseline.json"

# diag <lint> <file> [line] [column]
diag() {
  jq -cn --arg code "clippy::$1" --arg file "$2" --argjson line "${3:-1}" --argjson column "${4:-1}" \
    '{reason: "compiler-message", message: {code: {code: $code}, spans: [{is_primary: true, file_name: $file, line_start: $line, column_start: $column}]}}'
}
# the last message of a cargo run that finished
finished() { echo '{"reason":"build-finished","success":true}'; }
# the keys and counts the script makes of $TMP/in.json
counts() { rm -f "$CLIPPY_BASELINE"; "$SCRIPTS/clippy_ratchet.sh" "$TMP/in.json" --write-baseline >/dev/null; jq -cS . "$CLIPPY_BASELINE" | tr -d '\r'; }
base() { echo "$1" >"$CLIPPY_BASELINE"; }

test_keys_of_modules() {
  { diag too_many_lines src/cmd/iam_store/part.rs; diag too_many_lines src/cmd/acl.rs; diag too_many_lines src/lib.rs
    diag too_many_lines crates/x/src/internal/logger/audit/p.rs; diag too_many_lines crates/x/src/client.rs
    diag too_many_lines 'crates\y\src\a\b\c.rs'; diag too_many_lines tests/golden_xml.rs; finished; } >"$TMP/in.json"
  eq keys '{"crates/x/src/client.rs|clippy::too_many_lines":1,"crates/x/src/internal/logger|clippy::too_many_lines":1,"crates/y/src/a/b|clippy::too_many_lines":1,"src/cmd/acl.rs|clippy::too_many_lines":1,"src/cmd/iam_store|clippy::too_many_lines":1,"src/lib.rs|clippy::too_many_lines":1,"tests/golden_xml.rs|clippy::too_many_lines":1}' "$(counts)"
}
test_counts_per_module_and_lint_and_skips_other_lints_and_noise() {
  { diag too_many_lines src/cmd/iam/a.rs 1; diag too_many_lines src/cmd/iam/b.rs 2; diag excessive_nesting crates/x/src/a/b/c.rs
    diag needless_return src/cmd/iam/a.rs; diag min_ident_chars crates/x/src/a/b/c.rs 1 5; diag min_ident_chars crates/x/src/a/b/c.rs 2 5; diag many_single_char_names src/cmd/iam/a.rs
    echo 'not json'; echo '{"reason":"compiler-artifact"}'; finished; } >"$TMP/in.json"
  eq counts '{"crates/x/src/a/b|clippy::excessive_nesting":1,"crates/x/src/a/b|clippy::min_ident_chars":2,"src/cmd/iam|clippy::many_single_char_names":1,"src/cmd/iam|clippy::too_many_lines":2}' "$(counts)"
}
test_duplicates_count_once_and_test_modules_and_build_output_are_not_counted() {
  { diag too_many_lines src/cmd/x/a.rs 7 3; diag too_many_lines src/cmd/x/a.rs 7 3; diag too_many_lines src/cmd/x_gen.rs
    diag too_many_lines crates/x/tests/it/a.rs; diag min_ident_chars crates/x/src/a/tests/c.rs; diag min_ident_chars /cargo-target/debug/out/gen.rs; finished; } >"$TMP/in.json"
  eq counts '{"crates/x/tests/it/a.rs|clippy::too_many_lines":1,"src/cmd/x_gen.rs|clippy::too_many_lines":1,"src/cmd/x|clippy::too_many_lines":1}' "$(counts)"
  run "$SCRIPTS/clippy_ratchet.sh" "$TMP/in.json"
  has excluded "(2 diagnostics in build output" "$OUT"
}
test_a_rise_or_a_new_pair_fails_and_a_fall_passes() {
  { diag too_many_lines src/cmd/a/x.rs 1; diag too_many_lines src/cmd/a/y.rs 2; finished; } >"$TMP/in.json"
  base '{"src/cmd/a|clippy::too_many_lines":3}'
  run "$SCRIPTS/clippy_ratchet.sh" "$TMP/in.json"; eq better 0 "$CODE"; eq text "total 2 (baseline 3); improved by 1" "$OUT"
  base '{"src/cmd/a|clippy::too_many_lines":1}'
  run "$SCRIPTS/clippy_ratchet.sh" "$TMP/in.json"; eq worse 1 "$CODE"; has rise "REGRESSION src/cmd/a|clippy::too_many_lines: 1 -> 2" "$OUT"
  base '{}'
  run "$SCRIPTS/clippy_ratchet.sh" "$TMP/in.json"; eq new_pair 1 "$CODE"
}
test_a_broken_baseline_or_a_missing_input_fails() {
  { diag too_many_lines src/cmd/a/x.rs; finished; } >"$TMP/in.json"
  base 'not json'; run "$SCRIPTS/clippy_ratchet.sh" "$TMP/in.json"; eq broken 1 "$((CODE != 0))"
  base '{}'; run "$SCRIPTS/clippy_ratchet.sh" "$TMP/absent.json"; eq absent 1 "$((CODE != 0))"
}
test_the_baseline_is_not_written_above_its_total() {
  { diag too_many_lines src/cmd/a/x.rs 1; diag too_many_lines src/cmd/a/y.rs 2; finished; } >"$TMP/in.json"
  base '{"src/cmd/a|clippy::too_many_lines":1}'
  run "$SCRIPTS/clippy_ratchet.sh" "$TMP/in.json" --write-baseline
  eq refused 1 "$CODE"; has text "REFUSED: new total 2 exceeds the baseline total 1" "$OUT"
  has table "s3lite                            1      2" "$OUT"
  run "$SCRIPTS/clippy_ratchet.sh" "$TMP/in.json" --write-baseline --toolchain-rebase "new toolchain"
  eq rebased 0 "$CODE"; has family "clippy::too_many_lines               1 ->      2" "$OUT"
}

test_a_report_that_is_not_complete_is_refused() {
  base '{}'
  local what
  for what in empty null unfinished failed cut; do
    case $what in
      empty) : >"$TMP/in.json" ;;
      null) echo null >"$TMP/in.json" ;;
      unfinished) diag too_many_lines src/cmd/a/x.rs >"$TMP/in.json" ;;
      failed) echo '{"reason":"build-finished","success":false}' >"$TMP/in.json" ;;
      cut) { finished; printf '{"reason":"compiler-mess'; } >"$TMP/in.json" ;;
    esac
    run "$SCRIPTS/clippy_ratchet.sh" "$TMP/in.json"; eq "$what report" 2 "$CODE"
  done
}
test_totals_by_crate() {
  local n
  { for n in 1 2 3; do diag too_many_lines crates/s3lite-a/src/x/y/z.rs $n; done; diag too_many_lines crates/s3lite-a/src/z.rs
    for n in 1 2 3 4 5; do diag too_many_lines src/cmd/q/a.rs $n; done; finished; } >"$TMP/in.json"
  rm -f "$CLIPPY_BASELINE"
  run "$SCRIPTS/clippy_ratchet.sh" "$TMP/in.json" --write-baseline
  has crate "crates/s3lite-a                   0      4" "$OUT"
  has root "s3lite                            0      5" "$OUT"
}

test_a_record_that_is_no_object_inside_a_finished_report_is_refused() {
  base '{}'
  local record
  for record in null '"text"' '[1]' 7; do
    { echo "$record"; finished; } >"$TMP/in.json"
    run "$SCRIPTS/clippy_ratchet.sh" "$TMP/in.json"; eq "record $record" 2 "$CODE"
  done
}

test_a_baseline_with_a_byte_order_mark_or_a_nul_byte_is_refused() {
  { diag too_many_lines src/cmd/a/x.rs; finished; } >"$TMP/in.json"
  printf '\xef\xbb\xbf{"src/cmd/a|clippy::too_many_lines":1}' >"$CLIPPY_BASELINE"
  run "$SCRIPTS/clippy_ratchet.sh" "$TMP/in.json"; eq mark 2 "$CODE"
  printf '{"src/cmd/a|clippy::too_many\000_lines":1}' >"$CLIPPY_BASELINE"
  run "$SCRIPTS/clippy_ratchet.sh" "$TMP/in.json"; eq NUL 2 "$CODE"
}

test_a_lone_surrogate_in_a_baseline_lends_no_cap() {
  { diag too_many_lines $'src/cmd/\xef\xbf\xbd/x.rs'; finished; } >"$TMP/in.json"
  echo '{"src/cmd/\udcff|clippy::too_many_lines":1}' >"$CLIPPY_BASELINE"
  run "$SCRIPTS/clippy_ratchet.sh" "$TMP/in.json"; eq code 2 "$CODE"
}

run_tests
