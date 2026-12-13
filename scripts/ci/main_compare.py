#!/usr/bin/env python3
"""Compare the failing tests of a pull request with a clean checkout of its base commit (DOS-295).

  main_compare.py failed <branch.log>                    print the failing tests of a libtest log, one "<binary>\\t<test>" per line
  main_compare.py compare <branch.log> <main.log>        print the table; exit 1 unless every failure is pre-existing

Input is the output of `cargo test --workspace --lib --no-fail-fast 2>&1`, both streams in the order they were written: a
`Running unittests <src> (<path>/<binary>-<hash>)` line opens the tests of one binary, `test <name> ... FAILED` and the names
under `failures:` are its failures, `---- <name> stdout ----` opens what one failure wrote, `test result:` closes the binary.
A failing test is
  pre-existing  when it FAILED in the same binary on the base commit as well AND wrote the same failure there,
  new           in every other case.
The answer is "pre-existing only" only if, besides that, the branch log is fully accounted for: every binary ended with its
`test result` line, its count of failures matches the failures named, and cargo reported nothing else (an abort, a crash, a
build error). Anything the script cannot account for is new."""
import re
import sys

RUNNING = re.compile(r"^\s*Running (?:unittests )?(?:\S+ )?\((?:.*[/\\])?([^/\\()]+?)(?:-[0-9a-f]{16})?(?:\.exe)?\)\s*$")
RESULT = re.compile(r"^test (\S+)(?: - should panic)? \.\.\. (ok|FAILED|ignored)\b")
SUMMARY = re.compile(r"^test result: (ok|FAILED)\. \d+ passed; (\d+) failed;")
BLOCK = re.compile(r"^---- (\S+) stdout ----$")
LISTED = re.compile(r"^    (\S+)(?: - should panic)?$")
TARGETS = re.compile(r"^error: (\d+) targets? failed:")
# what cargo prints when something other than a failed test ended a run
BROKEN = re.compile(r"process didn't exit successfully|^error: could not compile|^error\[E\d+\]|^error: failed to ")
# the parts of a failure's output that differ from run to run of the same failure
VOLATILE = [(re.compile(r"^(thread '.*?') \(\d+\) "), r"\1 "), (re.compile(r"0x[0-9a-f]{6,}"), "0x?"),
            (re.compile(r"\.tmp[A-Za-z0-9]{6}\b"), ".tmp?"),
            (re.compile(r"\d{4}-\d\d-\d\d[T ]\d\d:\d\d:\d\d(\.\d+)?(Z|[+-]\d\d:\d\d)?"), "<time>")]


class Binary:
    def __init__(self, name):
        self.name, self.states, self.listed, self.output, self.summary = name, {}, set(), {}, None

    def failures(self):
        return {t for t, s in self.states.items() if s == "FAILED"} | self.listed


def signature(lines):
    """what a failing test wrote, from its first panic on (all of it when nothing panicked), without the volatile parts"""
    first = next((i for i, line in enumerate(lines) if " panicked at " in line), 0)
    out = []
    for line in lines[first:]:
        if line.startswith("note: run with `RUST_BACKTRACE"):
            continue
        for pattern, replacement in VOLATILE:
            line = pattern.sub(replacement, line)
        out.append(line.rstrip())
    return "\n".join(out).strip()


def parse(text):
    """([Binary], [what the log holds besides test failures])"""
    binaries, problems, block, listing, targets = [], [], None, False, []
    current = Binary("?")
    for line in text.splitlines():
        running, summary, opened = RUNNING.match(line), SUMMARY.match(line), BLOCK.match(line)
        if running:
            current = Binary(running.group(1))
            binaries.append(current)
            block, listing = None, False
        elif summary:
            current.summary = (summary.group(1), int(summary.group(2)))
            block, listing = None, False
        elif opened:
            block, listing = current.output.setdefault(opened.group(1), []), False
        elif line == "failures:":
            block, listing = None, True
        elif block is not None:
            block.append(line)
        elif listing and LISTED.match(line):
            current.listed.add(LISTED.match(line).group(1))
        else:
            result = RESULT.match(line)
            if result:
                current.states[result.group(1)] = result.group(2)
            if BROKEN.search(line):
                problems.append("%s: %s" % (current.name, line.strip()))
            if TARGETS.match(line):
                targets.append(int(TARGETS.match(line).group(1)))
    if not binaries:
        problems.append("no test binary ran (build error, or the run never started)")
    for binary in binaries:
        if binary.summary is None:
            problems.append("%s: no `test result` line: the test binary aborted or was killed, or the log is cut off" % binary.name)
            continue
        state, count = binary.summary
        if count != len(binary.failures()) or (state == "FAILED") != (count > 0):
            problems.append("%s: the result line is %s with %d failed, %d failing test(s) are named"
                            % (binary.name, state, count, len(binary.failures())))
    red = sum(1 for b in binaries if b.summary and b.summary[0] == "FAILED")
    for count in targets:
        if count != red:
            problems.append("cargo counts %d failed target(s), %d have failing tests" % (count, red))
    return binaries, problems


def results(binaries):
    """{(binary, test): ('ok'|'FAILED'|'ignored', signature of the failure or '')}"""
    out = {}
    for binary in binaries:
        for test, state in binary.states.items():
            out[(binary.name, test)] = (state, "")
        for test in binary.failures():
            out[(binary.name, test)] = ("FAILED", signature(binary.output.get(test, [])))
    return out


def failed(text):
    return sorted(k for k, (state, _) in results(parse(text)[0]).items() if state == "FAILED")


def compare(branch_text, main_text):
    """([(binary, test, verdict, on main)], [problems of the branch run], ok); verdict is 'pre-existing' or 'new'"""
    binaries, problems = parse(branch_text)
    on_branch, on_main = results(binaries), results(parse(main_text)[0])
    rows = []
    for key in sorted(k for k, (state, _) in on_branch.items() if state == "FAILED"):
        state, output = on_main.get(key, ("not run on main", ""))
        same = state == "FAILED" and output != "" and output == on_branch[key][1]
        if state == "FAILED" and not same:
            state = "FAILED, not with the same output"
        rows.append(key + ("pre-existing" if same else "new", state))
    return rows, problems, bool(rows) and not problems and all(r[2] == "pre-existing" for r in rows)


def table(rows):
    lines = ["| test | binary | on main | verdict |", "|---|---|---|---|"]
    for binary, test, verdict, state in rows:
        label = "same failure on main (pre-existing)" if verdict == "pre-existing" else "new on this branch"
        lines.append("| `%s` | %s | %s | %s |" % (test, binary, state, label))
    return "\n".join(lines)


def read(path):
    with open(path, encoding="utf-8", errors="replace") as f:
        return f.read()


def main(argv):
    if len(argv) >= 3 and argv[1] == "failed":
        for binary, test in failed(read(argv[2])):
            print("%s\t%s" % (binary, test))
        return 0
    if len(argv) == 4 and argv[1] == "compare":
        rows, problems, ok = compare(read(argv[2]), read(argv[3]))
        if rows:
            print(table(rows))
            new = sum(1 for r in rows if r[2] == "new")
            print("\n%d failing test(s): %d same failure on main (pre-existing), %d new on this branch" % (len(rows), len(rows) - new, new))
        else:
            print("The branch run failed without a failing test: nothing to compare, the failure is new.")
        if problems:
            print("\nNot explained by a failing test, so new on this branch:\n")
            print("\n".join("- %s" % p for p in problems))
        return 0 if ok else 1
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv))
