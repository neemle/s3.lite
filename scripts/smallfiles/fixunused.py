"""Handle the unused-import warnings that applysugg.py leaves (warned by one build target only), name by name.

applysugg.py removes an import that BOTH the lib build and the lib-test build call unused.  What one build alone calls unused
is either used by the other build (an import only the tests need: it becomes `#[cfg(test)] use ..;`, the used names of the
same `use` stay as they are) or sits in a file that only the test build compiles (it is simply removed).

usage: fixunused.py <check.json>      (the tree must be the one that was checked; run from the repository root)
"""
import collections
import json
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from index import Index  # noqa: E402
from rsx import parse_items, parse_use  # noqa: E402

REPO = os.path.abspath(os.environ.get("HUBS_REPO", ".")).replace(chr(92), "/")
NL = chr(10)


def collect(path):
    out = collections.defaultdict(lambda: collections.defaultdict(set))
    seen = set()
    for line in open(path, encoding="utf8", errors="ignore"):
        if not line.startswith("{"):
            continue
        try:
            m = json.loads(line)
        except Exception:
            continue
        if m.get("reason") != "compiler-message":
            continue
        d = m["message"]
        if d.get("level") != "warning" or (d.get("code") or {}).get("code") != "unused_imports":
            continue
        for s in d["spans"]:
            if not s.get("is_primary"):
                continue
            key = (s["file_name"], s["byte_start"], s["byte_end"])
            if key in seen:
                continue
            seen.add(key)
            txt = s["text"][0]["text"][s["column_start"] - 1 : s["column_end"] - 1] if s.get("text") else ""
            out[s["file_name"].replace(chr(92), "/")][s["byte_start"]].add(txt.strip())
    return out


def entry_names(segs, alias):
    names = {"::".join(segs), segs[-1]}
    if alias:
        names |= {alias, "%s as %s" % (segs[-1], alias), "%s as %s" % ("::".join(segs), alias)}
    return names


def lines_for(entries, attr, vis=""):
    groups = collections.OrderedDict()
    singles = []
    for segs, alias in entries:
        if alias or len(segs) < 2:
            singles.append("use %s%s;" % ("::".join(segs), " as " + alias if alias else ""))
        else:
            groups.setdefault(tuple(segs[:-1]), []).append(segs[-1])
    out = []
    for prefix, ns in groups.items():
        ns = sorted(set(ns))
        out.append("use %s::%s;" % ("::".join(prefix), ns[0]) if len(ns) == 1 else "use %s::{%s};" % ("::".join(prefix), ", ".join(ns)))
    return [attr + (vis + " " if vis else "") + l for l in out + singles]


def main():
    warn = collect(sys.argv[1])
    ix = Index(REPO)
    changed = 0
    for fn, spots in warn.items():
        path = REPO + "/" + fn
        mods = ix.by_file.get(path)
        if not mods:
            continue
        test_only = mods[0].is_test()
        text = mods[0].text
        items = [it for m in mods for it in m.items if it.kind == "use"]
        edits = []
        per_item = {}
        for off, unused in spots.items():
            it = next((i for i in items if i.astart <= off < i.end), None)
            if it is not None:
                per_item.setdefault(id(it), (it, set()))[1].update(unused)
        for it, unused in per_item.values():
            try:
                entries = parse_use(it)
            except Exception:
                continue
            keep, move = [], []
            for segs, alias, glob_ in entries:
                if glob_:
                    keep.append((segs, alias))
                    continue
                if entry_names(segs, alias) & unused:
                    move.append((segs, alias))
                else:
                    keep.append((segs, alias))
            if not move:
                continue
            attrs = "".join(a + NL for a in it.attrs if not a.startswith("#![") and "cfg(test)" not in a.replace(" ", ""))
            new = lines_for(keep, attrs, it.vis) if keep else []
            if not test_only and "cfg(test)" not in "".join(it.attrs).replace(" ", ""):
                new += lines_for(move, attrs + "#[cfg(test)]" + NL, it.vis)
            edits.append((it.astart, it.end, NL.join(new)))
        done = set()
        for s, e, new in sorted(edits, reverse=True):
            if (s, e) in done:
                continue
            done.add((s, e))
            if new == "" and text[e : e + 1] == NL:
                e += 1
            text = text[:s] + new + text[e:]
            changed += 1
        with open(path, "w", encoding="utf-8", newline="") as fh:
            fh.write(text)
    print("use items rewritten:", changed)


if __name__ == "__main__":
    main()
