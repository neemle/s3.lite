"""Widen the visibility the compiler reports as too narrow after a recut (DOS-93): E0624 (private method/function), E0616 (private
field), E0603 (private item).  A `pub(super)` item of a file that moved one module down is only visible in the unit now, so the
sibling files of the old module cannot name it; the definition becomes `pub(crate)`.

usage: fixpriv.py <check.json>      the tree must be exactly the one that was checked (run from the repository root)."""
import collections
import json
import os
import re
import sys

REPO = os.path.abspath(os.environ.get("HUBS_REPO", ".")).replace(chr(92), "/")
VIS = re.compile(r"^pub(\([^)]*\))?\s+")
edits = collections.defaultdict(dict)  # file -> {line: (col or None, kind)}


def rd(path):
    with open(os.path.join(REPO, path), encoding="utf8", newline="") as fh:
        return fh.read().split("\n")


def widen_line(path, line, col):
    edits[path][line] = col


fields = set()
for raw in open(sys.argv[1], encoding="utf8", errors="ignore"):
    if not raw.startswith("{"):
        continue
    try:
        m = json.loads(raw)
    except Exception:
        continue
    if m.get("reason") != "compiler-message":
        continue
    d = m["message"]
    if d.get("level") != "error":
        continue
    code = (d.get("code") or {}).get("code")
    if code in ("E0624", "E0603"):
        for s in d.get("spans", []):
            if not s.get("is_primary") and "private" in (s.get("label") or "") and not s["file_name"].startswith("/"):
                widen_line(s["file_name"].replace(chr(92), "/"), s["line_start"], s["column_start"])
        for c in d.get("children", []):
            for s in c.get("spans", []):
                if "private" in (s.get("label") or "") or "defined here" in (s.get("label") or "") or "defined here" in c.get("message", ""):
                    if not s["file_name"].startswith("/"):
                        widen_line(s["file_name"].replace(chr(92), "/"), s["line_start"], s["column_start"])
    elif code in ("E0616", "E0451"):
        mm = re.match(r"fields? ((?:`\w+`(?:, | and )?)+) of struct `(?:[\w:]*::)?(\w+)` (?:is|are) private", d["message"])
        sp = [s for s in d.get("spans", []) if s.get("is_primary")]
        if mm and sp:
            for fld in re.findall(r"`(\w+)`", mm.group(1)):
                fields.add((sp[0]["file_name"].split("/")[1], fld, mm.group(2)))

# fields: find `struct S` in the crate, then the field line
for crate, field, struct in sorted(fields):
    cdir = os.path.join(REPO, "crates", crate)
    rx = re.compile(r"\bstruct\s+%s\b" % re.escape(struct))
    done = False
    for r, ds, fs in os.walk(cdir):
        ds[:] = [x for x in ds if x != "target"]
        for f in fs:
            if not f.endswith(".rs"):
                continue
            p = os.path.join(r, f)
            rel = os.path.relpath(p, REPO).replace(chr(92), "/")
            lines = rd(rel)
            for i, ln in enumerate(lines):
                if rx.search(ln) and not ln.lstrip().startswith("//"):
                    depth = 0
                    for j in range(i, min(i + 400, len(lines))):
                        depth += lines[j].count("{") - lines[j].count("}")
                        if j > i and re.match(r"^\s+(pub(\([^)]*\))?\s+)?%s\s*:" % re.escape(field), lines[j]) and depth == 1:
                            widen_line(rel, j + 1, None)
                            done = True
                            break
                        if j > i and depth <= 0:
                            break
                    if not done and "(" in ln and ln.rstrip().endswith(";"):
                        pass
                if done:
                    break
            if done:
                break
        if done:
            break

n = 0
for path, lines_map in edits.items():
    lines = rd(path)
    for ln, col in lines_map.items():
        s = lines[ln - 1]
        ind = len(s) - len(s.lstrip())
        body = s[ind:]
        if col is not None and VIS.sub("", body).startswith("use "):
            col = None
        if col is not None and col - 1 >= ind and col - 1 < len(s):
            head, body = s[: col - 1], s[col - 1:]
        else:
            head = s[:ind]
        if body.startswith("pub(crate)") or body.startswith("pub "):
            continue
        body2 = VIS.sub("", body)
        lines[ln - 1] = head + "pub(crate) " + body2
        n += 1
    with open(os.path.join(REPO, path), "w", encoding="utf8", newline="") as fh:
        fh.write("\n".join(lines))
print("widened", n)
