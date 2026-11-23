"""Names the compiler could not find after a recut, found by their definition in the same crate (DOS-93).

For every `cannot find <thing> `X` in this scope` / `use of undeclared type X` and every `unresolved import crate::X` (a guess of
fixmissing.py: the line is removed) the crate's sources are searched for ONE definition `fn|struct|enum|trait|type|const|static|mod X`
at column 0 (nearest to the using file when there are several); the file gets `use crate::<module path>::X;` and the definition
becomes `pub(crate)`.  Module paths come from the file layout (a/b.rs, a/b/mod.rs), inline `mod` blocks of a file are named after it.

usage: fixmissing2.py <check.json>      the tree must be exactly the one that was checked (run from the repository root).
"""
import collections
import json
import os
import re
import sys

REPO = os.path.abspath(os.environ.get("HUBS_REPO", ".")).replace(chr(92), "/")
NL = chr(10)
RX_NAME = [
    re.compile(r"cannot find (?:function, tuple struct or tuple variant|function|type|value|struct, variant or union type|macro|trait|attribute macro|attribute|derive macro|struct|module or crate) `(\w+)` in this scope"),
    re.compile(r"failed to resolve: use of undeclared type `(\w+)`"),
    re.compile(r"failed to resolve: use of unresolved module or unlinked crate `(\w+)`"),
    re.compile(r"cannot find (?:module or crate|type) `(\w+)` in this scope"),
]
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
            if rel in ("lib.rs", "main.rs"):
                mod = []
            elif rel.endswith("/mod.rs"):
                mod = rel[:-7].split("/")
            else:
                mod = rel[:-3].split("/")
            with open(p, encoding="utf8", newline="") as fh:
                for i, ln in enumerate(fh.read().split(NL)):
                    m = DEF.match(ln)
                    if m:
                        out[m.group(3)].append((p, i, mod))
    defs[cd] = out
    return out


want = collections.defaultdict(set)
drop = collections.defaultdict(set)
for raw in open(sys.argv[1], encoding="utf8", errors="ignore"):
    if not raw.startswith("{"):
        continue
    try:
        m = json.loads(raw)
    except Exception:
        continue
    d = m.get("message") or {}
    if d.get("level") != "error" or not d.get("spans"):
        continue
    sp = next((s for s in d["spans"] if s.get("is_primary")), d["spans"][0])
    fn = sp["file_name"].replace(chr(92), "/")
    if fn.startswith("/") or ":" in fn[:3] or not fn.startswith("crates/"):
        continue
    mm = re.match(r"unresolved import `crate::(\w+)`$", d["message"])
    if mm:
        drop[fn].add(sp["line_start"])
        want[fn].add(mm.group(1))
        continue
    for rx in RX_NAME:
        mm = rx.search(d["message"])
        if mm:
            want[fn].add(mm.group(1))
            break

widen = set()
adds = collections.defaultdict(list)
miss = []
for fn, names in want.items():
    cd = fn.split("/")[1]
    cdefs = crate_defs(cd)
    for name in sorted(names):
        c = cdefs.get(name, [])
        if not c:
            modrs = os.path.join(REPO, os.path.dirname(fn), "mod.rs")
            rx_macro = re.compile(r"(?m)^[^/]*(?<![A-Za-z0-9_])%s(?![A-Za-z0-9_])" % re.escape(name))
            if os.path.exists(modrs) and rx_macro.search(open(modrs, encoding="utf8").read()) and not fn.endswith("/mod.rs"):
                adds[fn].append("use super::%s;" % name)  # made by a macro call of the facade (generic_error_type!(Name, ..))
                continue
            miss.append((fn, name))
            continue
        here = os.path.dirname(REPO + "/" + fn)
        if len(c) > 1:
            c = sorted(c, key=lambda x: -len(os.path.commonpath([os.path.dirname(x[0]), here])))
            best = len(os.path.commonpath([os.path.dirname(c[0][0]), here]))
            if len(os.path.commonpath([os.path.dirname(c[1][0]), here])) == best:
                miss.append((fn, name + " (ambiguous)"))
                continue
        p, i, mod = c[0]
        if p == REPO + "/" + fn:
            continue
        path = "crate::" + "::".join(mod + [name]) if mod else "crate::" + name
        adds[fn].append("use %s;" % path)
        widen.add((p, i))
n = 0
byf = collections.defaultdict(list)
for p, i in widen:
    byf[p].append(i)
for p, idx in byf.items():
    lines = open(p, encoding="utf8", newline="").read().split(NL)
    for i in idx:
        s = lines[i]
        if s.startswith("pub(crate)") or s.startswith("pub "):
            continue
        lines[i] = "pub(crate) " + re.sub(r"^pub(\([^)]*\))?\s+", "", s)
        n += 1
    open(p, "w", encoding="utf8", newline="").write(NL.join(lines))
nu = 0
for fn in set(adds) | set(drop):
    p = REPO + "/" + fn
    lines = open(p, encoding="utf8", newline="").read().split(NL)
    for ln in sorted(drop.get(fn, ()), reverse=True):
        if lines[ln - 1].strip().startswith("use crate::") and "{" not in lines[ln - 1]:
            del lines[ln - 1]
    text = NL.join(lines)
    new = [u for u in adds.get(fn, []) if u not in text]
    if new:
        head = []
        rest = text.split(NL)
        while rest and (rest[0].startswith("//!") or rest[0].startswith("#![")):
            head.append(rest.pop(0))
        if head and rest and rest[0] != "":
            head.append("")
        text = NL.join(head + new + rest)
        nu += len(new)
    open(p, "w", encoding="utf8", newline="").write(text)
print("use lines", nu, "widened", n, "unresolved", len(miss))
for fn, name in miss[:15]:
    print("  MISS", fn, name)
