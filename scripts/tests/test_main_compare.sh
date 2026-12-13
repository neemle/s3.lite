#!/usr/bin/env bash
# The comparison of failing tests with the base commit (scripts/ci/main_compare.sh).
. "$(dirname "$0")/lib.sh"
MC="$SCRIPTS/ci/main_compare.sh"

# binary <name> <test=ok|FAILED>...: the log of one test binary; MESSAGE replaces the panic text, THREAD its thread id
binary() {
  local name=$1 thread=${THREAD:-11} pair test passed=0; local bad=(); shift
  printf '     Running unittests src/lib.rs (/cargo-target/debug/deps/%s-0123456789abcdef)\n\nrunning %d tests\n' "$name" $#
  for pair; do
    printf 'test %s ... %s\n' "${pair%=*}" "${pair#*=}"
    if [ "${pair#*=}" = FAILED ]; then bad+=("${pair%=*}"); else passed=$((passed + 1)); fi
  done
  [ -z "${NO_SUMMARY:-}" ] || return 0
  if [ ${#bad[*]} -gt 0 ]; then
    printf '\nfailures:\n\n'
    for test in ${bad[*]}; do
      printf "%s\n\nthread '%s' (%d) panicked at src/a.rs:7:5:\n%s\nnote: run with \`RUST_BACKTRACE=1\` environment variable to display a backtrace\n\n" \
        "---- $test stdout ----" "$test" "$thread" "${MESSAGE:-boom $test}"
    done
    printf '\nfailures:\n'; printf '    %s\n' ${bad[*]}; echo
    printf 'test result: FAILED. %d passed; %d failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.0%ds\n\n' "$passed" ${#bad[*]} $((thread % 10))
    printf 'error: test failed, to rerun pass `-p %s --lib`\n' "$name"
  else
    printf 'test result: ok. %d passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.0%ds\n\n' "$passed" $((thread % 10))
  fi
}
# closing <binary>...: the list cargo ends the run with
closing() {
  local name
  if [ $# = 1 ]; then echo 'error: 1 target failed:'; else echo "error: $# targets failed:"; fi
  for name; do printf '    `-p %s --lib`\n' "$name"; done
}
CORE=$(binary s3lite_core a::ok_one=ok a::broken=FAILED)
END=$(closing s3lite_core)
# the same run on the base commit, complete
MAIN=$CORE$'\n'$END
# compare <branch text> <main text>
compare() { printf '%s\n' "$1" >"$TMP/branch.log"; printf '%s\n' "$2" >"$TMP/main.log"; run "$MC" compare "$TMP/branch.log" "$TMP/main.log"; }
pre() { has pre-existing "| \`$1\` | $2 | FAILED | same failure on main (pre-existing) |" "$OUT"; }
new() { has new "| \`$1\` | $2 | $3 | new on this branch |" "$OUT"; }
unexplained() { has section "Not explained by a failing test" "$OUT"; eq code 1 "$CODE"; }

test_the_same_failure_on_main_is_pre_existing() {
  compare "$CORE"$'\n'"$END" "$(THREAD=4242 binary s3lite_core a::ok_one=ok a::broken=FAILED)"$'\n'"$END"
  eq code 0 "$CODE"; pre a::broken s3lite_core
  has total "1 failing test(s): 1 same failure on main (pre-existing), 0 new on this branch" "$OUT"
}
test_failures_are_keyed_by_binary_and_test() {
  local log
  log="$CORE"$'\n'"$(binary s3lite_store a::broken=FAILED)"$'\n'"$(closing s3lite_core s3lite_store)"
  printf '%s\n' "$log" >"$TMP/branch.log"; run "$MC" failed "$TMP/branch.log"
  eq failed "$(printf 's3lite_core\ta::broken\ns3lite_store\ta::broken')" "$OUT"
  compare "$log" "$CORE"$'\n'"$(binary s3lite_store a::broken=ok)"$'\n'"$END"
  eq code 1 "$CODE"; pre a::broken s3lite_core; new a::broken s3lite_store ok
}
test_passing_or_missing_on_main_is_new() {
  local main
  for main in "" "$(binary s3lite_core a::broken=ok)" "$(binary s3lite_core a::other=ok)"; do
    compare "$CORE"$'\n'"$END" "$main"; eq code 1 "$CODE"; has verdict "new on this branch |" "$OUT"
  done
}
test_another_assertion_in_the_same_test_is_new() {
  local message
  for message in $'assertion `left == right` failed\n  left: 1\n right: 2' "boom a::broken and more"; do
    compare "$(MESSAGE=$message binary s3lite_core a::broken=FAILED)"$'\n'"$END" "$MAIN"
    eq code 1 "$CODE"; new a::broken s3lite_core "FAILED, not with the same output"
  done
}
test_a_changed_hex_value_is_new() {
  compare "$(MESSAGE='left: 0xdeadbeef00' binary s3lite_core a::broken=FAILED)"$'\n'"$END" \
    "$(MESSAGE='left: 0xdeadbeef01' binary s3lite_core a::broken=FAILED)"$'\n'"$END"
  eq code 1 "$CODE"; new a::broken s3lite_core "FAILED, not with the same output"
}
test_thread_ids_temp_names_and_times_do_not_make_a_failure_new() {
  compare "$(MESSAGE='/tmp/.tmpAb12Cd at 2026-01-02T03:04:05.5Z' THREAD=7 binary s3lite_core a::broken=FAILED)"$'\n'"$END" \
    "$(MESSAGE='/tmp/.tmpZz98Yy at 2027-02-03 04:05:06+01:00' THREAD=99 binary s3lite_core a::broken=FAILED)"$'\n'"$END"
  eq code 0 "$CODE"
}
test_the_same_message_at_another_line_is_new() {
  compare "${CORE//a.rs:7:5/a.rs:90:5}"$'\n'"$END" "$MAIN"; new a::broken s3lite_core "FAILED, not with the same output"; eq code 1 "$CODE"
}
test_a_failure_without_output_is_not_called_the_same() {
  local bare
  bare=$'     Running unittests src/lib.rs (/t/s3lite_core-0123456789abcdef)\ntest a::broken ... FAILED\ntest result: FAILED. 0 passed; 1 failed; 0 ignored\n'"$END"
  compare "$bare" "$bare"; eq code 1 "$CODE"; has verdict "new on this branch |" "$OUT"
}
test_an_abort_elsewhere_is_not_masked_by_a_known_failure() {
  local aborted cargo branch
  aborted=$(NO_SUMMARY=1 binary s3lite_store b::one=ok)
  cargo=$'error: test failed, to rerun pass `-p s3lite-store --lib`\n\nCaused by:\n  process didn\'t exit successfully: `/t/s3lite_store` (signal: 6, SIGABRT)'
  for branch in "$CORE"$'\n'"$aborted"$'\n'"$END" "$CORE"$'\n'"$aborted"$'\n'"$cargo"$'\n'"$END" "$aborted"$'\n'"$CORE"$'\n'"$END" \
    "$CORE"$'\n'"$aborted"$'\n'"${CORE//s3lite_core/x}"$'\n'"$(closing s3lite_core x)"; do
    compare "$branch" "$MAIN"; pre a::broken s3lite_core; unexplained
  done
}
test_a_crash_after_the_result_line_is_not_masked() {
  compare "$CORE"$'\n'"$(binary s3lite_store b::one=ok)"$'\nCaused by:\n  process didn\'t exit successfully: `/t/s` (signal: 11, SIGSEGV)\n'"$END" "$CORE"
  unexplained
}
test_a_build_error_next_to_a_known_failure_is_not_ok() {
  compare "$CORE"$'\nerror: could not compile `s3lite-store` (lib test) due to 1 previous error\n'"$END" "$CORE"; unexplained
}
test_more_failed_targets_than_failures_show_is_not_ok() {
  compare "$CORE"$'\n'"$(closing s3lite_core s3lite_store)" "$CORE"; unexplained
}
test_a_log_cut_off_before_the_end_of_the_run_is_not_ok() {
  local branch
  for branch in "$CORE" "$CORE"$'\n'"$(binary s3lite_store b::one=ok)" "$CORE"$'\nerror: 1 target failed:' \
    "$CORE"$'\nerror: 1 target failed:\n    `-p s3li' "$CORE"$'\n'"$END"$'\n'"$(binary s3lite_store b::one=ok)"; do
    compare "$branch" "$CORE"; unexplained; has reason "it is cut off" "$OUT"
  done
}
test_a_base_run_cut_off_inside_a_failure_is_not_pre_existing() {
  compare "$CORE"$'\n'"$END" "$(printf '%s\n' "$CORE" | awk '/^test result/ { exit } { print }')"
  eq code 1 "$CODE"
}
test_a_count_of_failures_that_are_not_named_is_not_ok() {
  compare "${CORE/1 passed; 1 failed/0 passed; 2 failed}"$'\n'"$END" "$CORE"; unexplained
}
test_a_should_panic_failure_is_seen() {
  printf '%s\n' "${CORE/test a::broken .../test a::broken - should panic ...}" >"$TMP/branch.log"
  run "$MC" failed "$TMP/branch.log"; eq failed "$(printf 's3lite_core\ta::broken')" "$OUT"
}
test_a_failed_run_without_failing_tests_is_not_ok() {
  compare 'error: could not compile `s3lite-core`' "$CORE"
  unexplained; has nothing "nothing to compare, the failure is new" "$OUT"
}

test_a_base_log_cut_after_the_result_line_proves_nothing() {
  local cut
  for cut in "$CORE" "${MAIN%%; 0 ignored*}" "$CORE"$'\nerror: 1 target failed:'; do
    compare "$CORE"$'\n'"$END" "$cut"; eq code 1 "$CODE"; has verdict "new on this branch |" "$OUT"
  done
}
# pointer addresses are compared as written (see the changed hex value above): a moved address makes a failure new
test_temp_names_that_differ_beyond_ascii_are_new() {
  compare "$(MESSAGE=$'/tmp/.tmpAAAAAA\xc3\xa9' binary s3lite_core a::broken=FAILED)"$'\n'"$END" \
    "$(MESSAGE=$'/tmp/.tmpBBBBBB\xc3\xa9' binary s3lite_core a::broken=FAILED)"$'\n'"$END"
  eq code 1 "$CODE"; new a::broken s3lite_core "FAILED, not with the same output"
}

test_a_build_error_behind_a_bare_line_break_is_seen() {
  local break
  for break in $'\r' $'\f' $'\xe2\x80\xa8'; do
    compare "$CORE"$'\nprogress'"$break"$'error: could not compile `other`\n'"$END" "$MAIN"
    unexplained; has reason "could not compile" "$OUT"
  done
}
# the last list is complete and names what failed: only the count of the earlier line can fail this log
test_a_count_of_failed_targets_that_does_not_match_fails_on_its_own() {
  compare "$CORE"$'\n'"$(closing s3lite_core s3lite_store)"$'\n'"$END" "$MAIN"
  unexplained; pre a::broken s3lite_core
  has reason "cargo counts 2 failed target(s), 1 have failing tests" "$OUT"
}

test_a_number_behind_the_opening_quote_of_a_message_is_not_a_thread_id() {
  compare "$(MESSAGE="thread ' (101) stalled" binary s3lite_core a::broken=FAILED)"$'\n'"$END" \
    "$(MESSAGE="thread ' (102) stalled" binary s3lite_core a::broken=FAILED)"$'\n'"$END"
  eq code 1 "$CODE"; new a::broken s3lite_core "FAILED, not with the same output"
}

run_tests
