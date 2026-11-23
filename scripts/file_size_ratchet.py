#!/usr/bin/env python3
"""File-size ratchet (owner rule 2026-11-22: crate files must be small, a folder per component, no part_NN slices).

No Rust source file may exceed LIMIT lines.  The files that are over today are the baseline (arch/file_size_baseline.json,
`offenders`: path -> lines); a baseline file may only shrink, a file that is not in the baseline must stay within the limit.
Data tables and generated files are listed under `exempt` with the reason (they are capped at their recorded size, too).
Fixtures, build output and node_modules are not sources.

    python scripts/file_size_ratchet.py check      # exit 1 when a file grew past its baseline or a new file is over the limit
    python scripts/file_size_ratchet.py update     # lower the baseline (refuses to raise a size or add an offender unless --force)
    python scripts/file_size_ratchet.py report     # the offenders per crate
"""
import json
import os
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BASELINE = os.path.join(ROOT, "arch", "file_size_baseline.json")
LIMIT = 300
SKIP_DIRS = {"node_modules", "fixtures", ".git"}  # "target" only as a cargo build directory, see skipped()


def skipped(parent, d):
    """a directory the walk leaves out; a source folder called `target` (logger/target, event/target) is a source"""
    if d == "target":
        return os.path.exists(os.path.join(parent, "Cargo.toml")) or os.path.exists(os.path.join(parent, "target", "CACHEDIR.TAG"))
    return d in SKIP_DIRS


def line_count(path):
    with open(path, encoding="utf8", errors="replace", newline="") as fh:
        data = fh.read()
    return data.count("\n") + (0 if data.endswith("\n") or not data else 1)


def sources(root=ROOT):
    out = {}
    tops = [os.path.join(root, "src"), os.path.join(root, "tests"), os.path.join(root, "crates")]
    for top in tops:
        for r, dirs, files in os.walk(top):
            dirs[:] = [d for d in dirs if not skipped(r, d)]
            for f in files:
                if f.endswith(".rs"):
                    p = os.path.join(r, f)
                    out[os.path.relpath(p, root).replace(os.sep, "/")] = line_count(p)
    return out


def load():
    if os.path.exists(BASELINE):
        with open(BASELINE, encoding="utf8") as fh:
            return json.load(fh)
    return {"limit": LIMIT, "offenders": {}, "exempt": {}}


def evaluate(now, base, limit=LIMIT):
    """(violations, offenders): files over the limit that the baseline does not allow"""
    bad = []
    allowed = dict(base.get("offenders", {}))
    for path, cap in base.get("exempt", {}).items():
        allowed[path] = cap["lines"] if isinstance(cap, dict) else cap
    offenders = {p: n for p, n in now.items() if n > limit}
    for p, n in sorted(offenders.items()):
        if p not in allowed:
            bad.append("%s: %d lines (limit %d, not in the baseline)" % (p, n, limit))
        elif n > allowed[p]:
            bad.append("%s: %d lines (baseline %d)" % (p, n, allowed[p]))
    return bad, offenders


def main():
    cmd = sys.argv[1] if len(sys.argv) > 1 else "check"
    force = "--force" in sys.argv
    base = load()
    limit = base.get("limit", LIMIT)
    now = sources()
    bad, offenders = evaluate(now, base, limit)
    exempt = base.get("exempt", {})
    if cmd == "report":
        per = {}
        for p, n in offenders.items():
            per.setdefault(p.split("/")[1] if p.startswith("crates/") else "(root)", []).append(n)
        for k in sorted(per, key=lambda k: -len(per[k])):
            print("%-28s %4d files over %d, largest %d" % (k, len(per[k]), limit, max(per[k])))
        print("total", len(offenders), "files over", limit, "(exempt:", len(exempt), ")")
        return 0
    if cmd == "update":
        if bad and not force:
            for b in bad:
                print("refusing to raise:", b)
            return 1
        new = {p: n for p, n in sorted(offenders.items()) if p not in exempt}
        base["limit"] = limit
        base["offenders"] = new
        with open(BASELINE, "w", encoding="utf8", newline="\n") as fh:
            json.dump(base, fh, indent=1, sort_keys=True)
            fh.write("\n")
        print("baseline written:", len(new), "offenders,", len(exempt), "exempt")
        return 0
    for b in bad:
        print("file size ratchet:", b)
    print("file size ratchet:", "FAILED" if bad else "ok", "- %d files over %d (baseline %d, exempt %d)" % (
        len(offenders), limit, len(base.get("offenders", {})), len(exempt)))
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
