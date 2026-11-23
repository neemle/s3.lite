"""`include_bytes!` / `include_str!` paths that a recut made wrong: the file moved one folder down, the relative path gets `../` (DOS-93).
usage: fixinclude.py <check.json>      the tree must be exactly the one that was checked."""
import json
import re
import sys

NL = chr(10)
hits = {}
for raw in open(sys.argv[1], encoding="utf8", errors="ignore"):
    if not raw.startswith("{"):
        continue
    try:
        d = json.loads(raw).get("message") or {}
    except Exception:
        continue
    if d.get("level") == "error" and "couldn't read" in d.get("message", ""):
        for s in d.get("spans", []):
            hits[(s["file_name"].replace(chr(92), "/"), s["line_start"])] = 1
files = {}
for (f, ln) in hits:
    files.setdefault(f, []).append(ln)
n = 0
for f, lns in files.items():
    L = open(f, encoding="utf8", newline="").read().split(NL)
    for ln in lns:
        s = L[ln - 1]
        s2 = re.sub(r'(include_(?:bytes|str)!\(\s*")', r"\1../", s, count=1)
        if s2 == s:
            s2 = re.sub(r'("(?:\.\./)*(?:tests|fixtures)/[^"]*")', lambda m: '"../' + m.group(1)[1:], s, count=1)
        if s2 != s:
            L[ln - 1] = s2
            n += 1
    open(f, "w", encoding="utf8", newline="").write(NL.join(L))
print("fixed", n)
