# The log reading of scripts/ci/main_compare.sh: libtest logs of `cargo test --workspace --lib --no-fail-fast 2>&1`, both
# streams in the order they were written. A `Running unittests <src> (<path>/<binary>-<hash>)` line opens the tests of one
# binary, `test <name> ... FAILED` and the names under `failures:` are its failures, `---- <name> stdout ----` opens what one
# failure wrote, `test result:` closes the binary.
# A failure is pre-existing only when the base log reaches the list of failed targets cargo prints last, too.
# -v mode=failed  <branch.log>              print "<binary>\t<test>" of every failing test, sorted
# -v mode=compare <branch.log> <main.log>   print the table; exit 1 unless every failure is pre-existing

# ---------------------------------------------------------------------------------------------------- reading of one log
# the name of the binary a `Running` line opens, or "" when the line is none
function running_binary(line,    rest, name, hash) {
  if (line !~ /^[ \t]*Running .*\)[ \t]*$/) return ""
  rest = line
  sub(/^[ \t]*Running /, "", rest)
  sub(/^unittests /, "", rest)
  if (rest !~ /^\(/) sub(/^[^ \t]+ /, "", rest)
  if (rest !~ /^\(/) return ""
  sub(/^\(/, "", rest)
  sub(/\)[ \t]*$/, "", rest)
  sub(/.*[\/\\]/, "", rest)
  if (rest == "" || rest ~ /[()]/) return ""
  sub(/\.exe$/, "", rest)
  if (length(rest) > 17) {
    hash = substr(rest, length(rest) - 16)
    if (substr(hash, 1, 1) == "-" && substr(hash, 2) ~ /^[0-9a-f]+$/) rest = substr(rest, 1, length(rest) - 17)
  }
  return rest
}

function problem(run, text) { problems[run, ++problem_count[run]] = text }

function add_failure(run, b, test) {
  if (!((run, b, test) in failure)) { failure[run, b, test] = 1; failure_name[run, b, ++failure_count[run, b]] = test }
}

# one line of the log number `run`
function read_line(run, line,    name, b, parts, test, state, number) {
  b = current[run]
  name = running_binary(line)
  if (name != "") {
    b = ++binaries[run]; current[run] = b; binary_name[run, b] = name
    in_block[run] = 0; listing[run] = 0; closing[run] = 0
    return
  }
  if (line ~ /^test result: (ok|FAILED)\. [0-9]+ passed; [0-9]+ failed;/) {
    split(line, parts, " ")
    state = parts[3]; sub(/\.$/, "", state)
    summary_state[run, b] = state; summary_failed[run, b] = parts[6] + 0
    in_block[run] = 0; listing[run] = 0
    return
  }
  if (line ~ /^---- [^ \t]+ stdout ----$/) {
    split(line, parts, " ")
    test = parts[2]
    block_test[run] = test; in_block[run] = 1; listing[run] = 0
    if (!((run, b, test) in output_lines)) output_lines[run, b, test] = 0
    return
  }
  if (line == "failures:") { in_block[run] = 0; listing[run] = 1; return }
  # the list of failed targets cargo closes a `--no-fail-fast` run with
  if (closing[run] && line ~ /^    `[^`]+`$/) { closing_listed[run]++; return }
  if (in_block[run]) {
    test = block_test[run]
    output[run, b, test, ++output_lines[run, b, test]] = line
    return
  }
  if (listing[run] && line ~ /^    [^ \t]+( - should panic)?$/) {
    test = substr(line, 5); sub(/ - should panic$/, "", test)
    add_failure(run, b, test)
    return
  }
  if (line ~ /^test [^ \t]+( - should panic)? \.\.\. (ok|FAILED|ignored)([^A-Za-z0-9_]|$)/) {
    split(line, parts, " ")
    test = parts[2]
    state = line
    sub(/^test [^ \t]+( - should panic)? \.\.\. /, "", state)
    state = state ~ /^ok/ ? "ok" : state ~ /^FAILED/ ? "FAILED" : "ignored"
    if (!((run, b, test) in states)) state_name[run, b, ++state_count[run, b]] = test
    states[run, b, test] = state
  }
  # what cargo prints when something other than a failed test ended a run
  if (line ~ /process didn't exit successfully|^error: could not compile|^error\[E[0-9]+\]|^error: failed to /) {
    test = line; sub(/^[ \t]+/, "", test); sub(/[ \t]+$/, "", test)
    problem(run, (b ? binary_name[run, b] : "?") ": " test)
  }
  if (line ~ /^error: [0-9]+ targets? failed:/) {
    split(line, parts, " ")
    targets[run, ++target_count[run]] = parts[2] + 0
    closing[run] = parts[2] + 0; closing_listed[run] = 0
  }
}

# ------------------------------------------------------------------------------------------- what the log says as a whole
# the parts of a failure's output that differ from run to run of the same failure (hex numbers are NOT among them: a changed
# value is another failure; a pointer address that moved makes a failure new, which is the safe direction)
function steady(line,    out, rest, at, after) {
  # the id stands behind the quote that closes the thread's name, never behind the one that opens it
  if (line ~ /^thread '/ && match(substr(line, 9), /' \([0-9]+\) /))
    line = substr(line, 1, RSTART + 8) " " substr(line, RSTART + 8 + RLENGTH)
  out = ""; rest = line
  while (match(rest, /\.tmp[A-Za-z0-9][A-Za-z0-9][A-Za-z0-9][A-Za-z0-9][A-Za-z0-9][A-Za-z0-9]/)) {
    at = RSTART
    after = substr(rest, at + 10, 1)
    # a byte beyond ASCII may belong to a longer name: the name is then kept as written
    if (after ~ /[A-Za-z0-9_]/ || after > "\177") { out = out substr(rest, 1, at); rest = substr(rest, at + 1); continue }
    out = out substr(rest, 1, at - 1) ".tmp?"; rest = substr(rest, at + 10)
  }
  line = out rest
  gsub(/[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9][T ][0-9][0-9]:[0-9][0-9]:[0-9][0-9](\.[0-9]+)?(Z|[+-][0-9][0-9]:[0-9][0-9])?/, "<time>", line)
  return line
}

# what a failing test wrote, from its first panic on (all of it when nothing panicked), without the volatile parts
function signature(run, b, test,    n, i, first, line, out) {
  n = output_lines[run, b, test]
  first = 1
  for (i = 1; i <= n; i++) if (index(output[run, b, test, i], " panicked at ")) { first = i; break }
  out = ""
  for (i = first; i <= n; i++) {
    line = output[run, b, test, i]
    if (index(line, "note: run with `RUST_BACKTRACE") == 1) continue
    line = steady(line)
    sub(/[ \t]+$/, "", line)
    out = out line "\n"
  }
  sub(/^[ \t\n]+/, "", out); sub(/[ \t\n]+$/, "", out)
  return out
}

# results[run, key] with key = binary "\t" test; a later binary of the same name overrides
function results(run,    b, i, test, key) {
  for (b = 1; b <= binaries[run]; b++) {
    for (i = 1; i <= state_count[run, b]; i++) {
      test = state_name[run, b, i]; key = binary_name[run, b] "\t" test
      result[run, key] = states[run, b, test]; written[run, key] = ""
      if (states[run, b, test] == "FAILED") add_failure(run, b, test)
    }
    for (i = 1; i <= failure_count[run, b]; i++) {
      test = failure_name[run, b, i]; key = binary_name[run, b] "\t" test
      result[run, key] = "FAILED"; written[run, key] = signature(run, b, test)
      if ((run, b) in summary_state) closed[run, key] = 1; else delete closed[run, key]
    }
  }
}

function judge_log(run,    b, red, i, count) {
  if (!binaries[run]) problem(run, "no test binary ran (build error, or the run never started)")
  red = 0
  for (b = 1; b <= binaries[run]; b++) {
    if (!((run, b) in summary_state)) {
      problem(run, binary_name[run, b] ": no `test result` line: the test binary aborted or was killed, or the log is cut off")
      continue
    }
    count = failure_count[run, b] + 0
    if (summary_failed[run, b] != count || (summary_state[run, b] == "FAILED") != (summary_failed[run, b] > 0))
      problem(run, binary_name[run, b] ": the result line is " summary_state[run, b] " with " summary_failed[run, b] " failed, " count " failing test(s) are named")
  }
  for (b = 1; b <= binaries[run]; b++) if (summary_state[run, b] == "FAILED") red++
  for (i = 1; i <= target_count[run]; i++)
    if (targets[run, i] != red) problem(run, "cargo counts " targets[run, i] " failed target(s), " red " have failing tests")
  # without that list nothing shows that the log reaches the end of the run
  if (red && (closing[run] != red || closing_listed[run] != red))
    problem(run, "the log does not end with the list of " red " failed target(s) cargo prints last: it is cut off")
}

FNR == 1 { run++ }
# the Python reader this replaces splits lines at every break it knows, the bare carriage return of a progress line too
{
  sub(/\r$/, "")
  pieces = split($0, piece, /\r|\f|\013|\034|\035|\036|\302\205|\342\200\250|\342\200\251/)
  if (pieces == 0) read_line(run, "")
  for (k = 1; k <= pieces; k++) read_line(run, piece[k])
}

END {
  # an empty main log has no records at all: the branch log is always run 1
  results(1); results(2); judge_log(1)
  n = 0
  for (pair in result) {
    split(pair, part, SUBSEP)
    if (part[1] != 1 || result[pair] != "FAILED") continue
    key = part[2]
    for (i = n; i > 0 && sorted[i] > key; i--) sorted[i + 1] = sorted[i]
    sorted[i + 1] = key; n++
  }
  if (mode == "failed") { for (i = 1; i <= n; i++) print sorted[i]; exit 0 }
  # a base log cut anywhere before the end of its run proves nothing
  complete = closing[2] > 0 && closing_listed[2] == closing[2]
  new = 0
  if (n) print "| test | binary | on main | verdict |\n|---|---|---|---|"
  for (i = 1; i <= n; i++) {
    key = sorted[i]; split(key, part, "\t")
    state = (2, key) in result ? result[2, key] : "not run on main"
    same = state == "FAILED" && written[2, key] != "" && written[2, key] == written[1, key] && (2, key) in closed && complete
    if (state == "FAILED" && !same) state = complete ? "FAILED, not with the same output" : "FAILED, in a run that is cut off"
    if (!same) new++
    print "| `" part[2] "` | " part[1] " | " state " | " (same ? "same failure on main (pre-existing)" : "new on this branch") " |"
  }
  if (n) printf "\n%d failing test(s): %d same failure on main (pre-existing), %d new on this branch\n", n, n - new, new
  else print "The branch run failed without a failing test: nothing to compare, the failure is new."
  if (problem_count[1]) {
    print "\nNot explained by a failing test, so new on this branch:\n"
    for (i = 1; i <= problem_count[1]; i++) print "- " problems[1, i]
  }
  exit (n && !new && !problem_count[1]) ? 0 : 1
}
