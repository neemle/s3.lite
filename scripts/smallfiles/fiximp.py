"""Apply the `use` lines the compiler suggests for unresolved names and missing traits (first suggestion of each diagnostic).
usage: fiximp.py <check.json>    the tree must be exactly the one that was checked.  Suggestions through macro expansions
(`::_::`) and lines that the file already has are skipped; a file is written once."""
import collections
import json
import os
import sys

REPO = os.path.abspath(os.environ.get("HUBS_REPO", ".")).replace(chr(92), "/")
edits = collections.defaultdict(dict)
for line in open(sys.argv[1], encoding="utf8", errors="ignore"):
    if not line.startswith("{"):
        continue
    try:
        m = json.loads(line)
    except Exception:
        continue
    if m.get("reason") != "compiler-message" or m["message"]["level"] != "error":
        continue
    d = m["message"]
    for ch in d.get("children", []):
        txt = ch.get("message", "")
        if "import" not in txt:
            continue
        for s in ch.get("spans", []):
            r = s.get("suggested_replacement")
            if r and r.startswith("use ") and "::_" not in r and not s["file_name"].startswith("/") and ":" not in s["file_name"][:3]:
                edits[s["file_name"].replace(chr(92), "/")][(s["byte_start"], r)] = 1
                break
        break
n = 0
for fn, es in edits.items():
    p = REPO + "/" + fn
    b = open(p, "rb").read()
    seen = set()
    for off, r in sorted(es, reverse=True):
        if r in seen or r.strip().encode() in b:
            continue
        seen.add(r)
        b = b[:off] + r.encode("utf8") + b[off:]
        n += 1
    open(p, "wb").write(b)
print(n, "imports in", len(edits), "files")
