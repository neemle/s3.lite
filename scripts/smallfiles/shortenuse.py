"""Shorten the `use crate::a::b::file::Name;` lines the name fixers wrote to the module that re-exports the name (DOS-93).

A fixer that finds a definition in a piece file names the piece (`amqp_uri_2`, a private module).  When the facade (mod.rs) of the
folder above re-exports the name with `use`, the line goes through the facade: `use crate::a::b::Name;`.  Applied while the facade
keeps re-exporting, so the path of a public name is the one the crate always had.

usage: shortenuse.py <crate dir name> ...      (from the repository root)
"""
import os
import re
import sys

REPO = os.path.abspath(os.environ.get("HUBS_REPO", ".")).replace(chr(92), "/")
USE = re.compile(r"^use crate::((?:\w+::)+)(\w+);$")
facade = {}


def mod_file(src, segs):
    base = os.path.join(src, *segs) if segs else src
    for cand in (base + ".rs", os.path.join(base, "mod.rs")):
        if os.path.exists(cand):
            return cand
    return None


def reexports(src, segs, name):
    key = (src, tuple(segs))
    if key not in facade:
        p = mod_file(src, segs) if segs else os.path.join(src, "lib.rs")
        facade[key] = open(p, encoding="utf8", newline="").read() if p and os.path.exists(p) else ""
    text = facade[key]
    for m in re.finditer(r"(?m)^(?:#\[[^\n]*\]\n)?pub(?:\(crate\))?\s+use\s+([^;]*);", text):
        body = m.group(1)
        if re.search(r"(?<![A-Za-z0-9_])%s(?![A-Za-z0-9_])" % re.escape(name), body):
            return True
    return False


def main():
    n = 0
    for crate in sys.argv[1:]:
        src = os.path.join(REPO, "crates", crate, "src")
        for r, ds, fs in os.walk(src):
            for f in fs:
                if not f.endswith(".rs"):
                    continue
                p = os.path.join(r, f)
                lines = open(p, encoding="utf8", newline="").read().split("\n")
                changed = False
                for i, ln in enumerate(lines):
                    m = USE.match(ln)
                    if not m:
                        continue
                    segs = m.group(1).split("::")[:-1]
                    name = m.group(2)
                    while len(segs) >= 2 and reexports(src, segs[:-1], name):
                        segs = segs[:-1]
                        changed = True
                    if changed:
                        lines[i] = "use crate::%s%s;" % ("::".join(segs) + "::" if segs else "", name)
                if changed:
                    open(p, "w", encoding="utf8", newline="").write("\n".join(lines))
                    n += 1
    print("files", n)


main()
