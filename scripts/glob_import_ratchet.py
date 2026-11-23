#!/usr/bin/env python3
"""Glob-import ratchet (owner rule 2026-11-22: no preludes, no cross-module glob imports hiding the real dependencies).

Counts per crate the `use path::*;` declarations of Rust sources: `private` (an import that hides dependencies: the goal is
zero) and `reexport` (`pub use path::*;` of a module facade, listed separately).  `use super::*;` inside a test module (a file
named tests.rs / *_tests.rs, a file under tests/, or the part of a file after its first `#[cfg(test)]`) is allowed and not
counted.  Counts may only go down (arch/glob_import_baseline.json); a crate that is not in the baseline starts at zero.

    python scripts/glob_import_ratchet.py check | update [--force] | report
"""
import json
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BASELINE = os.path.join(ROOT, "arch", "glob_import_baseline.json")
SKIP_DIRS = {"node_modules", "fixtures", ".git"}  # "target" only as a cargo build directory, see skipped()


def skipped(parent, d):
    """a directory the walk leaves out; a source folder called `target` (logger/target, event/target) is a source"""
    if d == "target":
        return os.path.exists(os.path.join(parent, "Cargo.toml")) or os.path.exists(os.path.join(parent, "target", "CACHEDIR.TAG"))
    return d in SKIP_DIRS
GLOB = re.compile(r"^[ \t]*(pub(?:\([^)]*\))?[ \t]+)?use[ \t][^;]*::\*[^;]*;", re.M)
SUPER_ONLY = re.compile(r"^[ \t]*use[ \t]+(?:super::)+\*;")
CFG_TEST = re.compile(r"^[ \t]*#\[cfg\(test\)\]", re.M)


def is_test_file(rel):
    name = os.path.basename(rel)
    return "/tests/" in rel or name == "tests.rs" or name.endswith("_tests.rs") or name.startswith("tests_")


def count_text(text, rel):
    cut = CFG_TEST.search(text)
    boundary = cut.start() if cut else len(text) + 1
    out = {"private": 0, "reexport": 0}
    for m in GLOB.finditer(text):
        line = m.group(0)
        if m.group(1):
            out["reexport"] += 1
        elif SUPER_ONLY.match(line) and (is_test_file(rel) or m.start() > boundary):
            continue
        else:
            out["private"] += 1
    return out


def count(root=ROOT):
    per = {}
    tops = [("s3lite", os.path.join(root, "src")), ("s3lite", os.path.join(root, "tests"))]
    crates = os.path.join(root, "crates")
    if os.path.isdir(crates):
        tops += [(d, os.path.join(crates, d)) for d in sorted(os.listdir(crates))]
    for name, top in tops:
        for r, dirs, files in os.walk(top):
            dirs[:] = [d for d in dirs if not skipped(r, d)]
            for f in files:
                if not f.endswith(".rs"):
                    continue
                p = os.path.join(r, f)
                rel = os.path.relpath(p, root).replace(os.sep, "/")
                with open(p, encoding="utf8", errors="replace") as fh:
                    c = count_text(fh.read(), rel)
                row = per.setdefault(name, {"private": 0, "reexport": 0})
                row["private"] += c["private"]
                row["reexport"] += c["reexport"]
    return {k: v for k, v in per.items() if v["private"] or v["reexport"]}


def total(rows):
    return {k: sum(r[k] for r in rows.values()) for k in ("private", "reexport")}


def main():
    cmd = sys.argv[1] if len(sys.argv) > 1 else "check"
    force = "--force" in sys.argv
    now = count()
    base = {}
    if os.path.exists(BASELINE):
        with open(BASELINE, encoding="utf8") as fh:
            base = json.load(fh)
    if cmd == "report":
        for k in sorted(now, key=lambda k: -now[k]["private"]):
            print("%-28s private %4d  reexport %4d" % (k, now[k]["private"], now[k]["reexport"]))
        print("total", total(now))
        return 0
    if cmd == "update":
        for k, row in now.items():
            for kind, v in row.items():
                if v > base.get(k, {}).get(kind, 10 ** 9) and not force:
                    print("refusing to raise %s %s: %d > %d" % (k, kind, v, base[k][kind]))
                    return 1
        with open(BASELINE, "w", encoding="utf8", newline="\n") as fh:
            json.dump(now, fh, indent=1, sort_keys=True)
            fh.write("\n")
        print("baseline written:", total(now))
        return 0
    bad = []
    for k, row in now.items():
        for kind, v in row.items():
            if v > base.get(k, {}).get(kind, 0):
                bad.append("%s %s: %d (baseline %d)" % (k, kind, v, base.get(k, {}).get(kind, 0)))
    for b in bad:
        print("glob import ratchet:", b)
    print("glob import ratchet:", "FAILED" if bad else "ok", total(now))
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
