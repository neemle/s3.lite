"""`type X is private` (a private type in the signature of an item that a test or sibling reaches): the definition becomes pub(crate) (DOS-93).
usage: fixprivtype.py <check.json> <crate dir name>"""
import json
import os
import re
import sys

names = set()
for raw in open(sys.argv[1], encoding="utf8", errors="ignore"):
    if not raw.startswith("{"):
        continue
    try:
        d = json.loads(raw).get("message") or {}
    except Exception:
        continue
    mm = re.match(r"type `(?:\w+::)*(\w+)` is private", d.get("message", "")) if d.get("level") == "error" else None
    if mm:
        names.add(mm.group(1))
n = 0
for r, ds, fs in os.walk(os.path.join("crates", sys.argv[2], "src")):
    for f in fs:
        if not f.endswith(".rs"):
            continue
        p = os.path.join(r, f)
        L = open(p, encoding="utf8", newline="").read().split(chr(10))
        ch = False
        for i, ln in enumerate(L):
            m = re.match(r"^(pub(?:\([^)]*\))?\s+)?(struct|enum|type|trait)\s+(\w+)", ln)
            if m and m.group(3) in names and not (ln.startswith("pub(crate)") or ln.startswith("pub ")):
                L[i] = "pub(crate) " + re.sub(r"^pub(\([^)]*\))?\s+", "", ln)
                ch = True
                n += 1
        if ch:
            open(p, "w", encoding="utf8", newline="").write(chr(10).join(L))
print("widened", n, sorted(names))
