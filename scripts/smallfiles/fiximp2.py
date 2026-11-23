"""E0432 `unresolved import` of a name that a facade used to bring (DOS-93): the import goes to the definition in the same crate.

For every primary span of an `unresolved import(s)` error the last identifier of the path is looked up as a column-0 definition of
the crate (the nearest one when there are several; the definition becomes `pub(crate)`), the span leaves its `use` statement
(whole line when it was the only name) and `use crate::<module path>::Name;` is added at the top of the file.

usage: fiximp2.py <check.json>      the tree must be exactly the one that was checked (run from the repository root)."""
import collections
import json
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
REPO = os.path.abspath(os.environ.get("HUBS_REPO", ".")).replace(chr(92), "/")
NL = chr(10)
DEF = re.compile(r"^(pub(?:\([^)]*\))?\s+)?(?:async\s+)?(?:unsafe\s+)?(fn|struct|enum|trait|type|const|static|mod|union)\s+(\w+)")
defs = {}


def crate_defs(cd):
    if cd in defs:
        return defs[cd]
    out = collections.defaultdict(list)
    root = os.path.join(REPO, "crates", cd, "src")
    for r, ds, fs in os.walk(root):
        for f in fs:
            if not f.endswith(".rs"):
                continue
            p = os.path.join(r, f).replace(chr(92), "/")
            rel = os.path.relpath(p, root).replace(chr(92), "/")
            mod = [] if rel in ("lib.rs", "main.rs") else (rel[:-7].split("/") if rel.endswith("/mod.rs") else rel[:-3].split("/"))
            with open(p, encoding="utf8", newline="") as fh:
                for i, ln in enumerate(fh.read().split(NL)):
                    m = DEF.match(ln)
                    if m:
                        out[m.group(3)].append((p, i, mod))
    defs[cd] = out
    return out


spans = collections.defaultdict(list)
for raw in open(sys.argv[1], encoding="utf8", errors="ignore"):
    if not raw.startswith("{"):
        continue
    try:
        d = json.loads(raw).get("message") or {}
    except Exception:
        continue
    if d.get("level") != "error" or (d.get("code") or {}).get("code") != "E0432":
        continue
    for s in d.get("spans", []):
        f = s["file_name"].replace(chr(92), "/")
        if s.get("is_primary") and f.startswith("crates/") and s["line_start"] == s["line_end"]:
            spans[f].append((s["line_start"], s["column_start"], s["column_end"]))

widen = set()
nfix = 0
for f, lst in spans.items():
    cd = f.split("/")[1]
    cdefs = crate_defs(cd)
    L = open(os.path.join(REPO, f), encoding="utf8", newline="").read().split(NL)
    adds = []
    for ln, c0, c1 in sorted(set(lst), reverse=True):
        seg = L[ln - 1][c0 - 1:c1 - 1]
        name = re.findall(r"\w+", seg)[-1] if re.findall(r"\w+", seg) else None
        if not name:
            continue
        here = os.path.dirname(REPO + "/" + f)
        c = [x for x in cdefs.get(name, []) if x[0] != REPO + "/" + f]
        if not c:
            continue
        if len(c) > 1:
            c = sorted(c, key=lambda x: -len(os.path.commonpath([os.path.dirname(x[0]), here])))
        p, i, mod = c[0]
        s = L[ln - 1]
        if "{" in s:
            a, b = c0 - 1, c1 - 1
            if s[b:b + 2] == ", ":
                b += 2
            elif s[a - 2:a] == ", ":
                a -= 2
            s2 = s[:a] + s[b:]
            L[ln - 1] = "" if re.search(r"\{\s*\}", s2) else s2
        else:
            L[ln - 1] = ""
        adds.append("use crate::%s%s;" % ("::".join(mod) + "::" if mod else "", name))
        widen.add((p, i))
        nfix += 1
    k = 0
    while k < len(L) and (L[k].startswith("//!") or L[k].startswith("#![") or L[k].strip() == ""):
        k += 1
    have = set(L)
    L[k:k] = [a for a in dict.fromkeys(adds) if a not in have]
    open(os.path.join(REPO, f), "w", encoding="utf8", newline="").write(NL.join(L))
byf = collections.defaultdict(list)
for p, i in widen:
    byf[p].append(i)
for p, idx in byf.items():
    L = open(p, encoding="utf8", newline="").read().split(NL)
    for i in idx:
        s = L[i]
        if not (s.startswith("pub(crate)") or s.startswith("pub ")):
            L[i] = "pub(crate) " + re.sub(r"^pub(\([^)]*\))?\s+", "", s)
    open(p, "w", encoding="utf8", newline="").write(NL.join(L))
print("fixed", nfix)
