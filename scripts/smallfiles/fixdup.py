"""Remove the second import of a name the compiler reports as `defined multiple times` (E0252): applies the `remove unnecessary
import` suggestion of the diagnostic (the span of the name plus its comma, or the whole `use` line).
usage: fixdup.py <check.json>      the tree must be exactly the one that was checked."""
import collections
import json
import os
import sys

REPO = os.path.abspath(os.environ.get("HUBS_REPO", ".")).replace(chr(92), "/")
edits = collections.defaultdict(set)
for line in open(sys.argv[1], encoding="utf8", errors="ignore"):
    if not line.startswith("{"):
        continue
    try:
        m = json.loads(line)
    except Exception:
        continue
    if m.get("reason") != "compiler-message":
        continue
    d = m["message"]
    if d["level"] != "error" or (d.get("code") or {}).get("code") != "E0252":
        continue
    for ch in d.get("children", []):
        for s in ch.get("spans", []):
            if s.get("suggested_replacement") == "" and not s["file_name"].startswith("/") and ":" not in s["file_name"][:3]:
                edits[s["file_name"].replace(chr(92), "/")].add((s["byte_start"], s["byte_end"]))
n = 0
for fn, es in edits.items():
    p = REPO + "/" + fn
    b = open(p, "rb").read()
    last = None
    for st, en in sorted(es, reverse=True):
        if last is not None and en > last:
            continue
        b = b[:st] + b[en:]
        last = st
        n += 1
    open(p, "wb").write(b)
print("removed", n, "duplicate imports in", len(edits), "files")
