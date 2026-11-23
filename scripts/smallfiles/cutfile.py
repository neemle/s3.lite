"""Cut the tail of a file into a new sibling file (DOS-93, for files that stay a few lines over the limit after recut.py).

usage: cutfile.py <file.rs> <new_stem> <marker line regex>
The tail starts at the first line matching the marker (the doc comments and attributes right above it go with it).  Marker on a
column-0 line (`impl ... for X {`, `fn`, a type): the new file gets the `use` lines of the file plus the tail.  Marker on an indented
line (a method of an impl block): the original is closed with `}` and the new file opens the same impl header, then the tail.
The new module is declared in the mod.rs of the directory (`mod new_stem;`); the compiler cleans the imports afterwards.
"""
import os
import re
import sys

NL = chr(10)


def head_uses(lines):
    out = []
    i = 0
    n = len(lines)
    while i < n:
        ln = lines[i]
        if ln.startswith("use ") or ln.startswith("pub use ") or ln.startswith("#[cfg(test)]") and i + 1 < n and lines[i + 1].startswith("use "):
            j = i
            while not lines[j].rstrip().endswith(";"):
                j += 1
            out.extend(lines[i : j + 1])
            i = j + 1
            continue
        if ln.strip() == "" or ln.startswith("//!"):
            i += 1
            continue
        break
    return out


def main():
    path, stem, marker = sys.argv[1], sys.argv[2], sys.argv[3]
    text = open(path, encoding="utf-8", newline="").read()
    lines = text.split(NL)
    rx = re.compile(marker)
    k = next(i for i, ln in enumerate(lines) if rx.search(ln))
    while k > 0 and (lines[k - 1].lstrip().startswith("///") or lines[k - 1].lstrip().startswith("#[")):
        k -= 1
    uses = head_uses(lines)
    inside = lines[k].startswith(" ")
    tail = lines[k:]
    keep = lines[:k]
    pre = []
    if inside:
        h = k
        while h > 0 and not (lines[h].startswith("impl") or lines[h].startswith("pub struct") or lines[h].startswith("pub trait")):
            h -= 1
        header = lines[h]
        while keep and keep[-1].strip() == "":
            keep.pop()
        keep.append("}")
        pre = [header]
        while h > 0 and (lines[h - 1].lstrip().startswith("///") or lines[h - 1].lstrip().startswith("#[")):
            h -= 1
            pre.insert(0, lines[h])
        pre = pre if pre[-1].startswith("impl") else pre
    new = uses + [""] + pre + tail
    d = os.path.dirname(path)
    open(os.path.join(d, stem + ".rs"), "w", encoding="utf-8", newline="").write(NL.join(new).rstrip(NL) + NL)
    open(path, "w", encoding="utf-8", newline="").write(NL.join(keep).rstrip(NL) + NL)
    mp = os.path.join(d, "mod.rs")
    m = open(mp, encoding="utf-8", newline="").read().split(NL)
    last = max(i for i, ln in enumerate(m) if re.match(r"(?:pub(?:\([a-z]+\))? )?mod \w+;", ln))
    m.insert(last + 1, "mod %s;" % stem)
    open(mp, "w", encoding="utf-8", newline="").write(NL.join(m))
    print("cut", len(tail), "lines into", stem)


if __name__ == "__main__":
    main()
