#!/usr/bin/env bash
# scripts/file_size_ratchet.sh and scripts/glob_import_ratchet.sh over small trees of their own.
. "$(dirname "$0")/lib.sh"

tree() { rm -rf "$TMP/root"; mkdir -p "$TMP/root/arch" "$TMP/root/crates/a/src" "$TMP/root/src"; export RATCHET_ROOT="$TMP/root"; }
# lines <count> <file>
lines() { mkdir -p "$(dirname "$TMP/root/$2")"; awk -v n="$1" 'BEGIN { for (i = 1; i <= n; i++) print "// x" }' >"$TMP/root/$2"; }
file() { mkdir -p "$(dirname "$TMP/root/$1")"; printf '%s' "$2" >"$TMP/root/$1"; }
size_base() { echo "$1" >"$TMP/root/arch/file_size_baseline.json"; }
size() { run "$SCRIPTS/file_size_ratchet.sh" "$1"; }
glob_base() { echo "$1" >"$TMP/root/arch/glob_import_baseline.json"; }
glob() { run "$SCRIPTS/glob_import_ratchet.sh" "$1" "${2:-}"; }
value() { jq -r "$1" "$TMP/root/arch/$2" | tr -d '\r'; }

test_a_file_over_the_limit_that_is_not_in_the_baseline_fails() {
  tree; size_base '{"limit":300,"offenders":{}}'; lines 301 crates/a/src/x.rs; lines 300 crates/a/src/y.rs
  size check
  eq code 1 "$CODE"
  eq output "file size ratchet: crates/a/src/x.rs: 301 lines (limit 300, not in the baseline)
file size ratchet: FAILED - 1 files over 300 (baseline 0, exempt 0)" "$OUT"
}
test_a_baseline_file_may_shrink_but_not_grow() {
  tree; size_base '{"limit":300,"offenders":{"crates/a/src/x.rs":400}}'
  lines 399 crates/a/src/x.rs; size check; eq shrunk 0 "$CODE"
  lines 401 crates/a/src/x.rs; size check; eq grown 1 "$CODE"; has message "401 lines (baseline 400)" "$OUT"
}
test_exempt_files_are_capped_at_their_recorded_size() {
  tree; size_base '{"limit":300,"offenders":{},"exempt":{"crates/a/src/db.rs":{"lines":1209,"reason":"data table"}}}'
  lines 1209 crates/a/src/db.rs; size check; eq capped 0 "$CODE"
  lines 1210 crates/a/src/db.rs; size check; eq over 1 "$CODE"
}
test_a_last_line_without_newline_is_counted() {
  tree; size_base '{"limit":1,"offenders":{}}'; file src/x.rs $'a\nb'
  size check; eq code 1 "$CODE"; has message "src/x.rs: 2 lines" "$OUT"
}
test_build_output_is_left_out_and_a_source_folder_called_target_is_not() {
  tree; size_base '{"limit":300,"offenders":{}}'
  file crates/a/Cargo.toml ''; lines 301 crates/a/target/built.rs; lines 301 crates/a/src/fixtures/f.rs
  size check; eq left_out 0 "$CODE"
  lines 301 crates/a/src/target/real.rs; size check; eq source 1 "$CODE"; has message "src/target/real.rs" "$OUT"
}
test_update_lowers_and_refuses_to_raise() {
  tree; size_base '{"limit":300,"offenders":{"crates/a/src/x.rs":400}}'
  lines 401 crates/a/src/x.rs; size update; eq refused 1 "$CODE"; has message "refusing to raise: crates/a/src/x.rs" "$OUT"
  lines 350 crates/a/src/x.rs; size update; eq written 0 "$CODE"
  eq baseline 350 "$(value '.offenders["crates/a/src/x.rs"]' file_size_baseline.json)"
}
test_private_and_reexport_globs_are_counted() {
  tree; file crates/a/src/x.rs $'use crate::prelude::*;\npub use inner::*;\nuse std::io::{self, Read};\n'
  glob_base '{}'
  glob check
  eq code 1 "$CODE"
  eq output "glob import ratchet: a private: 1 (baseline 0)
glob import ratchet: a reexport: 1 (baseline 0)
glob import ratchet: FAILED {'private': 1, 'reexport': 1}" "$OUT"
  glob_base '{"a":{"private":1,"reexport":1}}'
  glob check; eq allowed 0 "$CODE"
}
# total_of <file> <text>
total_of() { tree; file "$1" "$2"; glob report; printf '%s\n' "$OUT" | tail -1; }
test_super_glob_is_allowed_in_test_modules_only() {
  eq plain "total {'private': 1, 'reexport': 0}" "$(total_of crates/a/src/x.rs $'use super::*;\n')"
  eq test_file "total {'private': 0, 'reexport': 0}" "$(total_of crates/a/src/x/tests.rs $'use super::*;\n')"
  eq inline "total {'private': 0, 'reexport': 0}" "$(total_of crates/a/src/x.rs $'fn f() {}\n#[cfg(test)]\nmod tests {\n    use super::*;\n}\n')"
}
test_a_glob_in_a_group_or_across_lines_counts() {
  eq group "total {'private': 1, 'reexport': 0}" "$(total_of crates/a/src/x.rs $'use a::{b, c::*};\n')"
  eq spread "total {'private': 1, 'reexport': 0}" "$(total_of crates/a/src/x.rs $'use a::{\n    b,\n    c::*,\n};\n')"
}
test_glob_update_refuses_to_raise() {
  tree; file crates/a/src/x.rs $'use a::*;\nuse b::*;\n'; glob_base '{"a":{"private":1,"reexport":0}}'
  glob update; eq refused 1 "$CODE"; has message "refusing to raise a private: 2 > 1" "$OUT"
  glob update --force; eq forced 0 "$CODE"
  eq baseline 2 "$(value .a.private glob_import_baseline.json)"
}

test_a_crate_directory_with_a_space_in_its_name_is_counted() {
  tree; glob_base '{}'; file 'crates/my crate/src/x.rs' $'use a::*;\n'
  glob check; eq code 1 "$CODE"; has message "my crate private: 1" "$OUT"
}
test_a_failed_listing_of_the_crates_does_not_pass() {
  tree; glob_base '{}'; file crates/a/src/x.rs $'use a::*;\n'
  local real; real=$(command -v find)
  mkdir -p "$TMP/bin"
  printf '#!/usr/bin/env bash\nfor a; do [ "$a" = -maxdepth ] && exit 1; done\nexec %q "$@"\n' "$real" >"$TMP/bin/find"
  chmod +x "$TMP/bin/find"
  PATH="$TMP/bin:$PATH" run "$SCRIPTS/glob_import_ratchet.sh" check
  eq "the listing fails, so the check fails" 1 "$((CODE != 0))"
}
test_a_glob_behind_a_visibility_over_two_lines_counts() {
  eq reexport "total {'private': 0, 'reexport': 1}" "$(total_of crates/a/src/x.rs $'pub(in\n    crate) use x::*;\n')"
}
test_a_tab_in_a_path_does_not_borrow_the_cap_of_another_file() {
  tree; size_base '{"limit":300,"offenders":{"src/a.rs":400}}'; lines 350 $'src/a.rs\tb.rs'
  size check; eq code 1 "$CODE"; has message "not in the baseline" "$OUT"
}
test_a_source_folder_that_is_a_link_is_read() {
  tree; size_base '{"limit":300,"offenders":{}}'; glob_base '{}'
  rmdir "$TMP/root/src"; lines 301 real/big.rs; file real/g.rs $'use a::*;\n'; ln -s real "$TMP/root/src"
  size check; eq size 1 "$CODE"; has path "src/big.rs" "$OUT"
  glob check; eq glob 1 "$CODE"; has count "s3lite private: 1" "$OUT"
}
test_a_baseline_of_two_documents_is_refused() {
  tree; lines 350 crates/a/src/x.rs; file crates/a/src/g.rs $'use a::*;\n'
  size_base '{"offenders":{}}{"offenders":{"crates/a/src/x.rs":400}}'
  size check; eq size 2 "$CODE"
  glob_base '{}{"a":{"private":1,"reexport":0}}'
  glob check; eq glob 2 "$CODE"
  : >"$TMP/root/arch/glob_import_baseline.json"; glob check; eq empty 2 "$CODE"
}

test_two_directories_of_one_baseline_name_share_its_cap() {
  tree; glob_base '{"s3lite":{"private":1,"reexport":0}}'
  file src/x.rs $'use a::*;\n'; file crates/s3lite/src/y.rs $'use a::*;\n'
  glob check; eq code 1 "$CODE"; has sum "s3lite private: 2 (baseline 1)" "$OUT"
  glob update; eq refused 1 "$CODE"; has refusal "refusing to raise s3lite private: 2 > 1" "$OUT"
}
test_a_newline_in_a_baseline_key_lends_no_cap_to_another_path() {
  tree; size_base '{"limit":300,"offenders":{"src/old\n400\tsrc/new.rs":400}}'; lines 350 src/new.rs
  size check; eq code 1 "$CODE"; has message "src/new.rs: 350 lines (limit 300, not in the baseline)" "$OUT"
}
test_a_path_with_a_newline_is_judged_by_its_own_cap() {
  tree; size_base '{"limit":300,"offenders":{"src/a\nb.rs":400}}'; lines 350 $'src/a\nb.rs'
  size check; eq within 0 "$CODE"
  lines 401 $'src/a\nb.rs'; size check; eq grown 1 "$CODE"; has message "401 lines (baseline 400)" "$OUT"
}
test_a_cap_that_is_not_a_number_is_refused() {
  tree; size_base '{"limit":300,"offenders":{"src/x.rs":"400"}}'; lines 350 src/x.rs
  size check; eq size 2 "$CODE"
  file src/g.rs $'use a::*;\n'; glob_base '{"s3lite":{"private":"9","reexport":0}}'
  glob check; eq glob 2 "$CODE"
}
test_a_backslash_in_a_crate_name_is_part_of_the_name() {
  tree; glob_base '{"aa":{"private":1,"reexport":0}}'; file 'crates/a\141/src/x.rs' $'use a::*;\n'
  glob check; eq code 1 "$CODE"; has message 'a\141 private: 1 (baseline 0)' "$OUT"
}
test_a_tab_or_a_newline_in_a_crate_name_is_part_of_the_name() {
  local name
  for name in $'t\tb' $'n\nl'; do
    tree; glob_base '{}'; file "crates/$name/src/x.rs" $'use a::*;\n'
    glob check; eq "check of ${name@Q}" 1 "$CODE"; has message "$name private: 1 (baseline 0)" "$OUT"
    glob update; eq "update of ${name@Q}" 0 "$CODE"
    eq "key of ${name@Q}" 1 "$(jq -r --arg name "$name" '.[$name].private' "$TMP/root/arch/glob_import_baseline.json" | tr -d '\r')"
  done
}

test_a_lone_surrogate_in_a_baseline_lends_no_cap() {
  tree; size_base '{"limit":300,"offenders":{"src/a\n\udcff.rs":400}}'; lines 350 $'src/a\n\xef\xbf\xbd.rs'
  size check; eq size 2 "$CODE"
  tree; glob_base '{"a\n\udcff":{"private":0,"reexport":1}}'; file $'crates/a\n\xef\xbf\xbd/src/x.rs' $'pub use b::*;\n'
  glob check; eq glob 2 "$CODE"
}
test_a_bare_carriage_return_ends_a_line_of_a_source() {
  eq reexport "total {'private': 0, 'reexport': 1}" \
    "$(total_of crates/a/src/x.rs $'pub use std::fmt::Debug;\rpub use std::io::*;\n')"
}
test_a_baseline_with_a_byte_order_mark_or_a_nul_byte_is_refused() {
  tree; lines 350 src/x.rs; file src/g.rs $'use a::*;\n'
  printf '\xef\xbb\xbf{"limit":300,"offenders":{"src/x.rs":400}}' >"$TMP/root/arch/file_size_baseline.json"
  size check; eq "size, mark" 2 "$CODE"
  printf '{"limit":300,"offenders":{"src/x\000.rs":400}}' >"$TMP/root/arch/file_size_baseline.json"
  size check; eq "size, NUL" 2 "$CODE"
  printf '\xef\xbb\xbf{"s3lite":{"private":1,"reexport":0}}' >"$TMP/root/arch/glob_import_baseline.json"
  glob check; eq "glob, mark" 2 "$CODE"
  printf '{"s3li\000te":{"private":1,"reexport":0}}' >"$TMP/root/arch/glob_import_baseline.json"
  glob check; eq "glob, NUL" 2 "$CODE"
}
test_a_limit_or_a_list_that_is_false_is_refused() {
  local text
  tree; lines 1 src/x.rs
  for text in '{"limit":false,"offenders":{}}' '{"limit":null}' '{"limit":300,"offenders":false}' '{"exempt":false}'; do
    size_base "$text"; size check; eq "$text" 2 "$CODE"
  done
}

run_tests
