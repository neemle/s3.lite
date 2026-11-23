"""E0252 without a removal suggestion (the same name imported from two paths): delete the second, whole-line `use` (DOS-93).
usage: fixdup2.py <check.json>      the tree must be exactly the one that was checked."""
import collections
import json
import os
import sys

REPO = os.path.abspath(os.environ.get("HUBS_REPO", ".")).replace(chr(92), "/")
dels = collections.defaultdict(set)
for raw in open(sys.argv[1], encoding="utf8", errors="ignore"):
    if not raw.startswith("{"):
        continue
    try:
        m = json.loads(raw)
    except Exception:
        continue
    d = m.get("message") or {}
    if (d.get("code") or {}).get("code") != "E0252":
        continue
    for s in d.get("spans", []):
        if s.get("is_primary") and not s["file_name"].startswith("/"):
            dels[s["file_name"].replace(chr(92), "/")].add((s["line_start"], s["column_start"], s["column_end"]))
n = 0
for path, lines_set in dels.items():
    with open(os.path.join(REPO, path), encoding="utf8", newline="") as fh:
        lines = fh.read().split("\n")
    for ln, c0, c1 in sorted(lines_set, reverse=True):
        t = lines[ln - 1].strip()
        if t.startswith("use ") and t.endswith(";") and "{" not in t:
            del lines[ln - 1]
            n += 1
        elif "{" in lines[ln - 1]:
            s = lines[ln - 1]
            a, b = c0 - 1, c1 - 1
            if s[b:b + 2] == ", ":
                b += 2
            elif s[a - 2:a] == ", ":
                a -= 2
            lines[ln - 1] = s[:a] + s[b:]
            n += 1
    with open(os.path.join(REPO, path), "w", encoding="utf8", newline="") as fh:
        fh.write("\n".join(lines))
print("deleted", n)
