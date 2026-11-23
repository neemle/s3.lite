"""Merge the one-name `use` lines of a file that share a path prefix: `use a::B; use a::C;` -> `use a::{B, C};` (DOS-93).

Only top-level (column 0) lines `use <path>::<Name>;` without an attribute above them and without `as`; a group of at least two
lines becomes one statement at the position of its first line (wrapped at 100 columns).  The compiler-driven fixers
(fixmissing.py, fiximp.py) write one line per name; this keeps the files short.

usage: mergeuses.py <crate dir> ...
"""
import collections
import os
import re
import sys

NL = chr(10)
ONE = re.compile(r"^use ([A-Za-z_][A-Za-z0-9_:]*)::([A-Za-z_][A-Za-z0-9_]*);$")


def merge(text):
    lines = text.split(NL)
    groups = collections.OrderedDict()
    for i, l in enumerate(lines):
        m = ONE.match(l)
        if not m or (i > 0 and lines[i - 1].lstrip().startswith("#[")):
            continue
        if m.group(2) == "self":
            continue
        groups.setdefault(m.group(1), []).append((i, m.group(2)))
    drop = set()
    repl = {}
    for prefix, items in groups.items():
        if len(items) < 2:
            continue
        names = sorted({n for _, n in items}, key=lambda n: (not n[0].isupper(), n))
        one = "use %s::{%s};" % (prefix, ", ".join(names))
        if len(one) <= 100:
            text_ = one
        else:
            body, cur = [], ""
            for n in names:
                if len(cur) + len(n) + 2 > 92:
                    body.append("    " + cur.rstrip())
                    cur = ""
                cur += n + ", "
            body.append("    " + cur.rstrip())
            text_ = "use %s::{" % prefix + NL + NL.join(body) + NL + "};"
        repl[items[0][0]] = text_
        for i, _ in items[1:]:
            drop.add(i)
    out = []
    for i, l in enumerate(lines):
        if i in drop:
            continue
        out.append(repl.get(i, l))
    return NL.join(out)


n = 0
for cdir in sys.argv[1:]:
    for r, _, files in os.walk(os.path.join(cdir, "src")):
        for f in files:
            if not f.endswith(".rs") or f.endswith("_gen.rs"):
                continue
            p = os.path.join(r, f)
            with open(p, encoding="utf-8", newline="") as fh:
                t = fh.read()
            t2 = merge(t)
            if t2 != t:
                with open(p, "w", encoding="utf-8", newline="") as fh:
                    fh.write(t2)
                n += 1
print("files merged", n)
