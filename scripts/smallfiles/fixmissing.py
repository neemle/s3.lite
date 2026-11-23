"""Give the files of a recut unit the names the compiler could not find (DOS-93), without a glob.

For every error `cannot find <thing> `X` in this scope` (or `use of undeclared type/module X`) of a check json:
  1. the compiler's note `... `crate::a::b::X` exists but is inaccessible` -> `use crate::a::b::X;` and the definition becomes
     `pub(super)` / `pub(crate)` as far as the use needs;
  2. an explicit `use ...X;` / `use ... as X;` of the same unit at HEAD (the part files before the recut) -> the same line;
  3. otherwise `use crate::cmd::X;` (the name environment of the crate).
usage: fixmissing.py <check.json> [--ref HEAD]      the tree must be exactly the one that was checked.
"""
import collections
import json
import os
import re
import subprocess
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from preludenames import PRELUDE  # noqa: E402

REPO = os.path.abspath(os.environ.get("HUBS_REPO", ".")).replace(chr(92), "/")
NL = chr(10)
RX_NAME = [
    re.compile(r"cannot find (?:function, tuple struct or tuple variant|function|type|value|struct, variant or union type|macro|trait|attribute macro|attribute|derive macro|struct) `(\w+)` in this scope"),
    re.compile(r"failed to resolve: use of undeclared type `(\w+)`"),
    re.compile(r"failed to resolve: use of unresolved module or unlinked crate `(\w+)`"),
    re.compile(r"cannot find (?:module or crate|type) `(\w+)` in this scope"),
]
RX_INACC = re.compile(r"`(crate::[\w:]+::(\w+))` exists but is inaccessible")
USE = re.compile(r"^(?:pub(?:\([^)]*\))?\s+)?use\s+(.*?);", re.S | re.M)
ref = sys.argv[sys.argv.index("--ref") + 1] if "--ref" in sys.argv else "HEAD"


def expand(tree, prefix=""):
    """`a::{b, c as d, e::{f}}` -> [(a::b, b), (a::c, d), (a::e::f, f)]"""
    tree = tree.strip()
    out = []
    if "{" not in tree:
        path = prefix + tree
        m = re.match(r"(.*?)\s+as\s+(\w+)$", path)
        if m:
            out.append((m.group(1).strip(), m.group(2)))
        elif path.endswith("*"):
            pass
        else:
            out.append((path, path.split("::")[-1]))
        return out
    i = tree.index("{")
    head = prefix + tree[:i]
    depth, cur, parts = 0, "", []
    for ch in tree[i + 1:tree.rindex("}")]:
        if ch == "{":
            depth += 1
        elif ch == "}":
            depth -= 1
        if ch == "," and depth == 0:
            parts.append(cur)
            cur = ""
        else:
            cur += ch
    parts.append(cur)
    for p in parts:
        if p.strip():
            if p.strip() == "self":
                out.append((head.rstrip(":"), head.rstrip(":").split("::")[-1]))
            else:
                out += expand(p, head)
    return out


def old_uses(dirpath):
    """alias -> full path of every explicit use in the files that the directory had at ref (and its parent directory's own file)"""
    names = {}
    files = []
    d = dirpath
    for _ in range(3):  # a unit that was a single file at ref has no directory there: the parent's files are the ones
        files = [f for f in subprocess.run(["git", "ls-tree", "-r", "--name-only", ref, d + "/"], cwd=REPO, capture_output=True, text=True).stdout.split(NL) if f]
        if files:
            break
        d = os.path.dirname(d)
    for f in files:
        if not f.endswith(".rs"):
            continue
        txt = subprocess.run(["git", "show", ref + ":" + f], cwd=REPO, capture_output=True, text=True, encoding="utf-8", errors="ignore").stdout
        for m in USE.finditer(txt):
            if "pub" in m.group(0).split("use")[0]:
                continue
            for path, alias in expand(m.group(1)):
                if path.startswith(("super", "self")) or path.endswith("::*"):
                    continue
                names.setdefault(alias, path)
    return names


want = collections.defaultdict(dict)  # file -> name -> (kind, path)
widen = {}
for line in open(sys.argv[1], encoding="utf8", errors="ignore"):
    if not line.startswith("{"):
        continue
    try:
        m = json.loads(line)
    except Exception:
        continue
    if m.get("reason") != "compiler-message" or m["message"]["level"] != "error" or not m["message"]["spans"]:
        continue
    d = m["message"]
    name = None
    if d["message"].startswith("enum takes 2 generic arguments but 1 generic argument") and d["spans"]:
        sp0 = d["spans"][0]
        tx = sp0["text"][0]["text"][sp0["text"][0]["highlight_start"] - 1:sp0["text"][0]["highlight_end"] - 1] if sp0.get("text") else ""
        fn0 = sp0["file_name"].replace(chr(92), "/")
        if tx == "Result" and not fn0.startswith("/") and ":" not in fn0[:3]:
            want[fn0]["Result"] = "crate::prelude::Result"
        continue
    for rx in RX_NAME:
        mm = rx.search(d["message"])
        if mm:
            name = mm.group(1)
            break
    if not name:
        continue
    sp = d["spans"][0]
    fn = sp["file_name"].replace(chr(92), "/")
    if fn.startswith("/") or ":" in fn[:3]:
        continue
    path = None
    for ch in d.get("children", []):
        mm = RX_INACC.search(ch.get("message", ""))
        if mm and mm.group(2) == name:
            path = mm.group(1)
            for s in ch.get("spans", []):
                widen[(s["file_name"].replace(chr(92), "/"), s["line_start"])] = name
    want[fn][name] = path
byf = collections.defaultdict(list)
for (fn, ln), name in widen.items():
    byf[fn].append((ln, name))
nw = 0
for fn, lst in byf.items():
    p = REPO + "/" + fn
    src = open(p, encoding="utf-8", newline="").read().split(NL)
    for ln, name in lst:
        i = ln - 1
        if i < len(src) and re.match(r"\s*(async\s+)?(fn|struct|enum|const|static|type|trait)\b", src[i]):
            src[i] = re.sub(r"^(\s*)", lambda mo: mo.group(1) + "pub(super) ", src[i], count=1)
            nw += 1
    open(p, "w", encoding="utf-8", newline="").write(NL.join(src))
cache = {}
nuse = 0
for fn, names in want.items():
    p = REPO + "/" + fn
    text = open(p, encoding="utf-8", newline="").read()
    d = os.path.dirname(fn)
    if d not in cache:
        cache[d] = old_uses(d)
    lines = []
    for name in list(names):  # the file has the import, but gated to the test build: the normal build needs it too
        text2 = re.sub(r"#\[cfg\(test\)\]\n(use [^;]*\b%s\b[^;]*;)" % re.escape(name), r"\1", text)
        if text2 != text:
            text = text2
            del names[name]
    for name, path in sorted(names.items()):
        if path is None:
            path = cache[d].get(name)
        if path is None and name in PRELUDE and "mod prelude" in open(REPO + "/crates/" + fn.split("/")[1] + "/src/lib.rs", encoding="utf-8").read():
            path = PRELUDE[name]
        if path is None and "--no-fallback" in sys.argv:
            continue
        if path is None:
            cd = fn.split("/")[1]
            lib = open(REPO + "/crates/" + cd + "/src/lib.rs", encoding="utf-8").read()
            path = ("crate::cmd::" if "pub use super::*" in lib else "crate::") + name
        if path.endswith("::" + name):
            lines.append("use %s;" % path)
        else:
            lines.append("use %s as %s;" % (path, name))
    for l in lines:  # the import exists, but only for the test build: it is needed by the normal build too
        text = text.replace("#[cfg(test)]" + NL + l, l)
    block = NL.join(l for l in lines if l not in text) + NL
    if block.strip():
        head = []
        rest = text.split(NL)
        while rest and (rest[0].startswith("//!") or rest[0].startswith("#![")):
            head.append(rest.pop(0))
        if head and rest and rest[0] != "":
            head.append("")
        text = NL.join(head + block.split(NL)[:-1] + rest) if head else block + text
        nuse += len(lines)
    open(p, "w", encoding="utf-8", newline="").write(text)
print("use lines", nuse, "in", len(want), "files; widened", nw)
