"""Re-indent the first line of items that recut.py cut out of an impl block (the item text starts after its indentation).

A line that starts in column 0 while the brace depth is >= 1 and the line is not inside a string or block comment gets
4 spaces per depth level.  Only the files named on the command line are touched.

usage: indentfix.py <file.rs> ...       (or: indentfix.py --map <recut map jsonl>  for every new file of the map)
"""
import json
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from rsx import scan  # noqa: E402

NL = chr(10)


def fix(text):
    toks = scan(text)
    spans = [(t.s, t.e) for t in toks if t.k in ("st", "cm") and text.count(NL, t.s, t.e)]
    ends = {}
    depth_at = []
    d = 0
    opens = sorted((t.s, t.t) for t in toks if t.k == "p" and t.t in "{}")
    out = []
    pos = 0
    oi = 0
    si = 0
    spans.sort()
    changed = False
    lines = text.split(NL)
    off = 0
    d = 0
    for ln in lines:
        start = off
        # depth at the start of the line: braces before `start`
        while oi < len(opens) and opens[oi][0] < start:
            d += 1 if opens[oi][1] == "{" else -1
            oi += 1
        inside = False
        while si < len(spans) and spans[si][1] <= start:
            si += 1
        if si < len(spans) and spans[si][0] < start < spans[si][1]:
            inside = True
        if ln and ln[0] not in " \t" and d >= 1 and not inside and not ln.startswith("}") and not ln.startswith(")") and not ln.startswith("]"):
            ln = "    " * d + ln
            changed = True
        out.append(ln)
        off = start + len(lines[len(out) - 1]) + 1
    return NL.join(out), changed


def main():
    files = sys.argv[1:]
    if files and files[0] == "--map":
        mp = sys.argv[2]
        files = []
        for line in open(mp, encoding="utf8"):
            line = line.strip()
            if line:
                for p, _ in json.loads(line)["new"]:
                    if p.endswith(".rs") and os.path.exists(p):
                        files.append(p)
        files = sorted(set(files))
    n = 0
    for f in files:
        t = open(f, encoding="utf-8", newline="").read()
        t2, ch = fix(t)
        if ch:
            open(f, "w", encoding="utf-8", newline="").write(t2)
            n += 1
    print("files re-indented", n, "of", len(files))


if __name__ == "__main__":
    main()
