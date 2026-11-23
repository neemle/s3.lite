"""Move named items out of a Rust file into a new sibling file (DOS-93), for the few files that stay over the limit after recut.py.

usage: cutfile.py <file> <new file stem> <name,name,...> [--vis pub(super)]

The names are free functions/types at column 0, or methods (4 spaces) of ONE impl block; methods go into a new `impl` block with
the same header.  The leading `use` lines of the file are copied (the compiler removes the unused ones afterwards: applysugg.py).
Doc comments and attributes above an item travel with it.  Free items that move get `--vis` (default pub(super)) when they were
private, and the old file does `use <stem>::{names};` so that its own code keeps working; `mod <stem>;` is added to the parent
module file (mod.rs of the folder, or the file that declares the module).
"""
import os
import re
import sys

NL = chr(10)
ITEM = re.compile(r"^(?P<ind> *)(?P<vis>pub(?:\([^)]*\))?\s+)?(?:(?:async|const|unsafe|extern\s+\"[^\"]*\")\s+)*(?:fn|struct|enum|trait|type|const|static)\s+(?P<name>\w+)")


def find_blocks(lines):
    """item name -> (first line, last line, indent) for items at column 0 and methods at 4 spaces (comment/attribute lines included)"""
    out = {}
    n = len(lines)
    i = 0
    while i < n:
        m = ITEM.match(lines[i])
        if not m or len(m.group("ind")) not in (0, 4):
            i += 1
            continue
        ind = len(m.group("ind"))
        start = i
        while start > 0 and (lines[start - 1].lstrip().startswith(("//", "#[")) and len(lines[start - 1]) - len(lines[start - 1].lstrip()) == ind):
            start -= 1
        # the end: the first line at the same indent that is `}` (or a `;`-terminated one-liner)
        j = i
        if lines[i].rstrip().endswith(";") and "{" not in lines[i]:
            end = i
        else:
            while j < n and not (lines[j].startswith(" " * ind + "}") and not lines[j].startswith(" " * (ind + 1))):
                j += 1
                if j < n and ind == 0 and re.match(r"\S", lines[j]) and lines[j].startswith("}"):
                    break
            end = j
        out.setdefault(m.group("name"), (start, end, ind))
        i += 1
    return out


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    vis = "pub(super)"
    if "--vis" in sys.argv:
        vis = sys.argv[sys.argv.index("--vis") + 1]
        args = [a for a in args if a != vis]
    path, stem, names = args[0], args[1], args[2].split(",")
    text = open(path, encoding="utf-8", newline="").read()
    lines = text.split(NL)
    blocks = find_blocks(lines)
    # leading use statements (multi-line included)
    head_end = 0
    i = 0
    while i < len(lines):
        l = lines[i]
        if l.startswith(("use ", "pub use ", "#[cfg(test)]")) or (l == "" and head_end):
            if l.startswith("use ") or l.startswith("pub use "):
                while not lines[i].rstrip().endswith(";"):
                    i += 1
                head_end = i + 1
            i += 1
        elif l.startswith("//!") or l.startswith("#![") or l == "":
            i += 1
        else:
            break
    header = NL.join(lines[:head_end])
    moved = []
    impl_header = None
    for nm in names:
        if nm not in blocks:
            raise SystemExit("no item " + nm)
        moved.append((nm,) + blocks[nm])
    moved.sort(key=lambda x: x[1])
    method = moved[0][3] == 4
    if method:
        ih = moved[0][1]
        while not re.match(r"^impl\b", lines[ih]):
            ih -= 1
        impl_header = lines[ih]
    body = []
    for nm, s, e, ind in moved:
        chunk = lines[s:e + 1]
        if not method and ind == 0 and not re.match(r"^\s*pub", chunk[next(k for k, c in enumerate(chunk) if ITEM.match(c))]):
            k = next(k for k, c in enumerate(chunk) if ITEM.match(c))
            chunk[k] = vis + " " + chunk[k]
        body.append(NL.join(chunk))
    new_text = header + NL + NL
    if method:
        new_text += impl_header + NL + (NL + NL).join(body) + NL + "}" + NL
    else:
        new_text += (NL + NL).join(body) + NL
    d = os.path.dirname(path)
    with open(os.path.join(d, stem + ".rs"), "w", encoding="utf-8", newline="") as fh:
        fh.write(new_text)
    drop = set()
    for nm, s, e, ind in moved:
        for k in range(s, e + 1):
            drop.add(k)
        if e + 1 < len(lines) and lines[e + 1] == "":
            drop.add(e + 1)
    rest = [l for k, l in enumerate(lines) if k not in drop]
    if not method:
        use = "use %s::{%s};" % (stem, ", ".join(sorted(names)))
        rest.insert(head_end if head_end else 0, use)
    with open(path, "w", encoding="utf-8", newline="") as fh:
        fh.write(NL.join(rest))
    # register the new module next to the old one
    base = os.path.basename(path)[:-3]
    modfile = os.path.join(d, "mod.rs")
    if base == "mod":
        modfile = path
    if not os.path.exists(modfile):
        modfile = os.path.join(os.path.dirname(d), os.path.basename(d) + ".rs")
    t = open(modfile, encoding="utf-8", newline="").read()
    decl = "mod %s;" % base
    if decl in t:
        t = t.replace(decl, decl + NL + "mod %s;" % stem, 1)
    else:
        t = t.rstrip(NL) + NL + "mod %s;" % stem + NL
    with open(modfile, "w", encoding="utf-8", newline="") as fh:
        fh.write(t)
    print("moved", len(moved), "items to", stem, "registered in", modfile)


main()
