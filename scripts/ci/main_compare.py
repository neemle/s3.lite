#!/usr/bin/env python3
"""Compare the failing tests of a pull request with a clean checkout of the base branch (DOS-295).

  main_compare.py failed <branch.log>                    print the failing tests of a libtest log, one "<binary>\\t<test>" per line
  main_compare.py compare <branch.log> <main.log>        print the table; exit 1 when a failure is new on the branch

Input is the plain output of `cargo test --workspace --lib --no-fail-fast`: a `Running unittests <src> (<path>/<binary>-<hash>)`
line opens the tests of one binary, `test <name> ... FAILED` is a failure. A failing test is
  pre-existing  when it FAILED in the same binary on the base branch as well,
  new           when it passed on the base, or does not exist there, or the base log has no result for it.
A branch log that has no failing test at all but belongs to a failed run (a build error, a crash) cannot be compared: that is new."""
import re
import sys

RUNNING = re.compile(r"^\s*Running unittests (?:\S+ )?\((?:.*[/\\])?([^/\\()]+?)(?:-[0-9a-f]{16})?(?:\.exe)?\)\s*$")
RESULT = re.compile(r"^test (\S+) \.\.\. (ok|FAILED|ignored)\b")


def results(text):
    """{(binary, test): 'ok'|'FAILED'|'ignored'}"""
    out, binary = {}, "?"
    for line in text.splitlines():
        m = RUNNING.match(line)
        if m:
            binary = m.group(1)
            continue
        m = RESULT.match(line)
        if m:
            out[(binary, m.group(1))] = m.group(2)
    return out


def failed(text):
    return sorted(k for k, v in results(text).items() if v == "FAILED")


def compare(branch_text, main_text):
    """([(binary, test, verdict)], ok); verdict is 'pre-existing' or 'new'"""
    on_main = results(main_text)
    rows = []
    for binary, test in failed(branch_text):
        state = on_main.get((binary, test))
        rows.append((binary, test, "pre-existing" if state == "FAILED" else "new", state or "not run on main"))
    return rows, all(r[2] == "pre-existing" for r in rows) and bool(rows)


def table(rows):
    lines = ["| test | binary | on main | verdict |", "|---|---|---|---|"]
    for binary, test, verdict, state in rows:
        label = "same failure on main (pre-existing)" if verdict == "pre-existing" else "new on this branch"
        lines.append("| `%s` | %s | %s | %s |" % (test, binary, "FAILED" if verdict == "pre-existing" else state, label))
    return "\n".join(lines)


def main(argv):
    if len(argv) >= 3 and argv[1] == "failed":
        for binary, test in failed(open(argv[2], encoding="utf-8", errors="replace").read()):
            print("%s\t%s" % (binary, test))
        return 0
    if len(argv) == 4 and argv[1] == "compare":
        branch = open(argv[2], encoding="utf-8", errors="replace").read()
        main_text = open(argv[3], encoding="utf-8", errors="replace").read()
        rows, ok = compare(branch, main_text)
        if not rows:
            print("The branch run failed without a failing test (build error or crash): nothing to compare, the failure is new.")
            return 1
        print(table(rows))
        new = [r for r in rows if r[2] == "new"]
        print("\n%d failing test(s): %d same failure on main (pre-existing), %d new on this branch" % (len(rows), len(rows) - len(new), len(new)))
        return 0 if ok else 1
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv))
