"""Unwrap the file of an inline `mod NAME { .. }` item that recut.py moved into a file of the same name (DOS-93).

recut.py writes a piece file `NAME.rs` (or `NAME_2.rs` when the stem collides) holding the item `mod NAME { .. }` and declares
`mod NAME;` in the facade: the path becomes `unit::NAME::NAME`, where the code (serde `with = "NAME"`, `unit::NAME::f()`) says
`unit::NAME`.  The file itself becomes the module: the wrapper goes, the body is dedented by 4, the doc comment of the item turns
into an inner doc comment, the `use` lines of the piece (copied imports) are dropped, and `NAME_2.rs` is renamed `NAME.rs` (with
its `mod` line in the facade) when no `NAME.rs` is there.

usage: unwrapmod.py [--apply] <crate dir name> ...      (from the repository root; only files of the crates named)
"""
import os
import re
import subprocess
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from rsx import scan  # noqa: E402

NL = chr(10)
REPO = os.path.abspath(os.environ.get("HUBS_REPO", ".")).replace(chr(92), "/")
MODRX = re.compile(r"^(pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*\{\s*$")


def dedent(lines):
    """4 spaces off every line that does not start inside a multi-line string or comment"""
    text = NL.join(lines)
    spans = sorted((t.s, t.e) for t in scan(text) if t.k in ("st", "cm") and text.count(NL, t.s, t.e))
    out, off, si = [], 0, 0
    for ln in lines:
        while si < len(spans) and spans[si][1] <= off:
            si += 1
        inside = si < len(spans) and spans[si][0] < off < spans[si][1]
        out.append(ln[4:] if ln.startswith("    ") and not inside else ln)
        off += len(ln) + 1
    return out


def candidates(crates):
    out = subprocess.run(["git", "ls-files", "-o", "--exclude-standard", "crates"], cwd=REPO, capture_output=True, text=True).stdout.split(NL)
    for f in out:
        if f.endswith(".rs") and f.split("/")[1] in crates:
            yield f


def main():
    apply = "--apply" in sys.argv
    crates = [a for a in sys.argv[1:] if not a.startswith("--")]
    n = 0
    for f in candidates(crates):
        p = REPO + "/" + f
        lines = open(p, encoding="utf8", newline="").read().split(NL)
        stem = os.path.basename(f)[:-3]
        hit = None
        for i, l in enumerate(lines):
            m = MODRX.match(l)
            if m and re.sub(r"_\d+$", "", stem) == m.group(2):
                hit = (i, m)
                break
        if not hit:
            continue
        i, m = hit
        name = m.group(2)
        j = next((k for k in range(i + 1, len(lines)) if lines[k] == "}"), None)
        if j is None or any(x.strip() for x in lines[j + 1:]):
            print("SKIP (not alone)", f)
            continue
        d0 = i
        while d0 > 0 and (lines[d0 - 1].startswith("///") or lines[d0 - 1].startswith("#[")):
            d0 -= 1
        head = lines[:d0]
        if any(x.strip() and not x.startswith("use ") and not x.startswith("    ") and x.strip() not in ("",) and not x.startswith(")") and not x.startswith("}") for x in head):
            # multi-line use lists start with `use` and continue indented / closed by `};`: anything else is real code
            odd = [x for x in head if x.strip() and not re.match(r"^(use |\s+\S|\}|\)|//)", x)]
            if odd:
                print("SKIP (code before)", f, odd[:2])
                continue
        attrs = [x for x in lines[d0:i] if x.startswith("#[")]
        docs = [re.sub(r"^///", "//!", x) for x in lines[d0:i] if x.startswith("///")]
        body = dedent(lines[i + 1:j])
        inner = []
        for a in attrs:
            if a.startswith("#[allow") or a.startswith("#[warn") or a.startswith("#[deny"):
                inner.append("#!" + a[1:])
        text = NL.join(docs + inner + ([""] if docs or inner else []) + body) + NL
        target = p
        if stem != name and not os.path.exists(os.path.dirname(p) + "/" + name + ".rs"):
            target = os.path.dirname(p) + "/" + name + ".rs"
            fac = os.path.dirname(p) + "/mod.rs"
            ft = open(fac, encoding="utf8", newline="").read()
            ft2 = re.sub(r"(\bmod\s+)%s(\s*;)" % re.escape(stem), r"\g<1>%s\g<2>" % name, ft)
            if apply:
                open(fac, "w", encoding="utf8", newline="").write(ft2)
        elif stem != name:
            print("KEEP name", f, "(collision with %s.rs)" % name)
        n += 1
        print("unwrap", f, "->", os.path.relpath(target, REPO).replace(chr(92), "/"))
        if apply:
            open(target, "w", encoding="utf8", newline="").write(text)
            if target != p:
                os.remove(p)
    print("files", n)


main()
