"""Give the test files of a recut unit the imports of the unit they tested (DOS-93).

A test file that said `use super::*;` saw everything its parent slice imported; after the recut the parent is a facade.  For every
file that has name errors in a check json, the `use` lines (private ones, at column 0, one statement each) of the unit as it was at
a reference commit (the file `<unit>.rs` or the files of the folder `<unit>/`, the nearest ancestor that existed) are added to the
file; the compiler's unused-import warnings (applysugg.py) remove what it does not need.

usage: testheader.py <check.json> [--ref ae7152880] [--all]     (the tree must be the one that was checked)
"""
import collections
import json
import os
import re
import subprocess
import sys

NL = chr(10)
REPO = os.path.abspath(os.environ.get("HUBS_REPO", ".")).replace(chr(92), "/")
ref = sys.argv[sys.argv.index("--ref") + 1] if "--ref" in sys.argv else "ae7152880"
NAME_ERR = re.compile(r"cannot find|unresolved import|undeclared|not found in this scope|no method named|not in scope|is not a member")


def git(*a):
    return subprocess.run(["git"] + list(a), cwd=REPO, capture_output=True, text=True, encoding="utf8", errors="ignore").stdout


def uses_of(text):
    out = []
    for m in re.finditer(r"(?ms)^(use [^;]*;)", text):
        stmt = m.group(1)
        pre = text[: m.start()].rstrip(NL).split(NL)[-1] if m.start() else ""
        if pre.startswith("#[cfg"):
            continue
        out.append(re.sub(r"\s+", " ", stmt).replace("{ ", "{").replace(" }", "}"))
    return out


def old_uses(path):
    parts = path.split("/")
    for k in range(len(parts) - 1, 1, -1):
        anc = "/".join(parts[:k])
        files = []
        single = git("show", "%s:%s.rs" % (ref, anc))
        if single:
            files.append(single)
        listing = [f for f in git("ls-tree", "-r", "--name-only", ref, anc + "/").split(NL) if f.endswith(".rs")]
        for f in listing:
            files.append(git("show", "%s:%s" % (ref, f)))
        if files:
            if re.search(r"(^|_|/)tests?$", anc):  # `use super::*` of a tests module reaches the imports of its parent
                parent = "/".join(parts[: k - 1])
                files.append(git("show", "%s:%s.rs" % (ref, parent)) or git("show", "%s:%s/mod.rs" % (ref, parent)))
            lines = []
            for t in files:
                for u in uses_of(t):
                    if u not in lines and ("::*;" not in u or "--globs" in sys.argv):
                        lines.append(u)
            return lines
    return []


def main():
    bad = collections.defaultdict(int)
    for raw in open(sys.argv[1], encoding="utf8", errors="ignore"):
        if not raw.startswith("{"):
            continue
        try:
            d = json.loads(raw).get("message") or {}
        except Exception:
            continue
        if d.get("level") != "error" or not NAME_ERR.search(d.get("message", "")):
            continue
        for s in d.get("spans", []):
            if s.get("is_primary") and s["file_name"].startswith("crates/"):
                f = s["file_name"].replace(chr(92), "/")
                if re.search(r"(tests?|_tests)(/|\.rs)", f) or "--all" in sys.argv:
                    bad[f] += 1
    n = 0
    for f in sorted(bad):
        p = os.path.join(REPO, f)
        text = open(p, encoding="utf8", newline="").read()
        have = set(uses_of(text))
        add = [u for u in old_uses(f) if u not in have and not u.startswith("use super::")]
        if not add:
            continue
        L = text.split(NL)
        k = 0
        while k < len(L) and (L[k].startswith("//!") or L[k].startswith("#![") or L[k].strip() == ""):
            k += 1
        L[k:k] = add
        open(p, "w", encoding="utf8", newline="").write(NL.join(L))
        n += 1
        print(f, "+", len(add))
    print("files", n)


main()
