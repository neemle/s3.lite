#!/usr/bin/env python3
"""Census and ratchet of the process-wide mutable statics ("globals") and of every reference to process-wide state.

    python scripts/appstate/globals_census.py                    # print the census
    python scripts/appstate/globals_census.py --check            # exit 1 when anything grew over arch/globals_baseline.json
    python scripts/appstate/globals_census.py --write-baseline   # lower the baseline (refuses to raise it)
    python scripts/appstate/globals_census.py --csv out.csv      # one row per static (file, name, kind, uses)

What is counted (non-test source only: files under tests/ or <unit>_tests/, tests.rs, *_test.rs, *_tests.rs, code after the
first `#[cfg(test)]`):
* statics: module-level `static` items that hold mutable or lazily built state (sync cells, atomics, `Lazy`/`LazyLock`
  values behind a `global*` name, `Svc` slots, channels) and every static listed in scripts/appstate/map.json.  Constant tables (`Lazy<Regex>`, metric descriptors, `&str`)
  are not state and not counted.
* global_uses: references to a name that is (or was, see scripts/appstate/map.json) such a static.
* accessor_uses: `app()` calls, the single accessor of the AppState (docs: spec node "AppState phase 1 result").
The ratchet: `statics`, `global_uses` and `statics + global_uses + accessor_uses` ("refs") may only go down, in total and
per file (a file that had no static or reference may not get one).  Steps B and C of the AppState migration lower the
numbers; a new `static` that needs a process-wide cell is a violation until the owner lists it in the baseline by hand.

The allow-list (scripts/appstate/allowlist.json, design section 7 of the AppState spec) names the statics that may stay
process-wide for good, each group with the one-line reason: logging, process hooks, registries filled once, pure caches,
buffer pools.  An allowed static and the references to it are not counted by the ratchet (they are listed in the
printout as `allowed`); an entry that matches no static is stale and fails `--check`.
"""
import argparse
import collections
import csv
import json
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import rsscan as R  # noqa: E402

ROOT = os.path.dirname(os.path.dirname(HERE))
BASELINE = os.path.join(ROOT, "arch", "globals_baseline.json")
MAPFILE = os.path.join(HERE, "map.json")
ALLOWFILE = os.path.join(HERE, "allowlist.json")

SYNC = re.compile(r"\b(RwLock|Mutex|Atomic\w*|ArcSwap\w*|Svc|OnceCell|OnceLock|Once|mpsc|oneshot|watch|broadcast|Semaphore|"
                  r"Notify|PubSub|Cell|Singleton|CancellationToken)\b")
LAZY = re.compile(r"\b(Lazy|LazyLock)\b")
PAYLOAD = re.compile(r"\b(Regex|MetricDescriptor|SingleHandler|StreamTypeHandler|KVS|HelpKVS|HelpKVS|SigningMethod)\b")
IDENT = re.compile(r"[A-Za-z_]\w*")


def kind_of(ty):
    t = re.sub(r"\s+", "", ty)
    for k in ("Svc<", "AtomicPointer", "ArcSwap", "RwLock", "Mutex", "Atomic", "mpsc", "Once", "Lazy<Arc<", "Lazy<", "LazyLock<"):
        if k in t:
            return k.rstrip("<")
    return "other"


def is_state(name, ty):
    if PAYLOAD.search(ty):
        return False
    if SYNC.search(ty):
        return True
    return bool(LAZY.search(ty)) and name.startswith(("global", "Global", "GLOBAL_"))


def load_map():
    if not os.path.exists(MAPFILE):
        return {}
    with open(MAPFILE, encoding="utf-8") as f:
        return json.load(f).get("statics", {})


def load_allow():
    """{(file, name): reason} of the allow-list."""
    if not os.path.exists(ALLOWFILE):
        return {}
    with open(ALLOWFILE, encoding="utf-8") as f:
        doc = json.load(f)
    out = {}
    for g in doc.get("allow", []):
        for rel, names in g["files"].items():
            for n in names:
                out[(rel, n)] = g["reason"]
    return out


def split_allowed(statics, allow=None):
    """(counted, allowed, stale): the statics split by the allow-list, and the allow-list keys that match no static."""
    allow = load_allow() if allow is None else allow
    found = {(s["file"], s["name"]) for s in statics}
    counted = [s for s in statics if (s["file"], s["name"]) not in allow]
    allowed = [s for s in statics if (s["file"], s["name"]) in allow]
    return counted, allowed, sorted(k for k in allow if k not in found)


def non_test_text(rel, text):
    """The code of a source file that is not test code (blanked: comments and strings removed)."""
    code = R.blank(text)
    lines = code.split("\n")
    cut = R.cfg_test_line(lines)
    return "\n".join(lines[:cut - 1]) if cut else code


def collect(root=ROOT):
    sources, statics, reg = {}, [], load_map()
    for rel, p in R.rust_files(root, include_tests=False):
        text = R.read(p)
        code = non_test_text(rel, text)
        sources[rel] = code
        for s in R.module_statics(text, R.blank(text)):
            if s["start"] < len(code) and (s["name"] in reg or is_state(s["name"], s["ty"])):
                statics.append(dict(file=rel, name=s["name"], ty=re.sub(r"\s+", " ", s["ty"]), kind=kind_of(s["ty"]),
                                    span=(s["start"], s["end"])))
    return sources, statics


def count_uses(sources, statics, allowed=()):
    """{file: n} of references to state statics (old names), and {file: n} of `app()` calls.

    A name that an allowed static of the same file also carries (`globalRootCAs` of the kernel env) is not counted there."""
    own = {(a["file"], a["name"]) for a in allowed}
    names = {s["name"]: R.crate_of(s["file"]) for s in statics}
    for n, v in load_map().items():
        names[n] = "*"
    spans = collections.defaultdict(list)
    for s in statics:
        spans[s["file"]].append(s["span"])
    uses, acc, per_name = collections.Counter(), collections.Counter(), collections.Counter()
    app_re = re.compile(r"(?<!fn )\bapp\(\)")
    for rel, code in sources.items():
        crate = R.crate_of(rel)
        acc[rel] += len(app_re.findall(code))
        for m in IDENT.finditer(code):
            owner = names.get(m.group())
            if (rel, m.group()) in own:
                continue
            if owner is None or (owner not in ("*", crate) and not m.group().startswith(("global", "Global", "GLOBAL_"))):
                continue
            if any(a <= m.start() < b for a, b in spans.get(rel, ())):
                continue
            uses[rel] += 1
            per_name[m.group()] += 1
    return uses, +acc, per_name


def summarize(root=ROOT):
    sources, every = collect(root)
    statics, allowed, stale = split_allowed(every)
    uses, acc, per_name = count_uses(sources, statics, allowed)
    st = collections.Counter(s["file"] for s in statics)
    refs = collections.Counter()
    for c in (st, uses, acc):
        refs.update(c)
    out = dict(
        statics=_block(st), global_uses=_block(uses), accessor_uses=_block(acc), refs=_block(refs),
    )
    return out, statics, per_name, allowed, stale


def _block(c):
    by_crate = collections.Counter()
    for f, n in c.items():
        by_crate[R.crate_of(f)] += n
    return dict(total=sum(c.values()), by_crate=dict(sorted(by_crate.items())), by_file=dict(sorted(c.items())))


def compare(base, cur, per_file=True):
    """List of regression messages (empty = ratchet holds); per_file=False compares the totals only."""
    msgs = []
    for key in ("statics", "global_uses", "refs"):
        b, c = base[key], cur[key]
        if c["total"] > b["total"]:
            msgs.append("%s: %d > baseline %d" % (key, c["total"], b["total"]))
        for f, n in (c["by_file"].items() if per_file else ()):
            if n > b["by_file"].get(f, 0):
                msgs.append("%s: %s has %d (baseline %d)" % (key, f, n, b["by_file"].get(f, 0)))
    return msgs


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--root", default=ROOT)
    ap.add_argument("--baseline", default=BASELINE)
    ap.add_argument("--check", action="store_true")
    ap.add_argument("--write-baseline", action="store_true")
    ap.add_argument("--csv")
    ap.add_argument("--json", action="store_true")
    a = ap.parse_args(argv)
    cur, statics, per_name, allowed, stale = summarize(a.root)
    if a.csv:
        with open(a.csv, "w", newline="", encoding="utf-8") as f:
            w = csv.writer(f)
            w.writerow(["file", "name", "kind", "uses"])
            for s in sorted(statics, key=lambda s: (s["file"], s["name"])):
                w.writerow([s["file"], s["name"], s["kind"], per_name.get(s["name"], 0)])
    if a.json:
        print(json.dumps({k: v["total"] for k, v in cur.items()}))
    else:
        print("statics %d, global_uses %d, accessor_uses %d, refs %d (allowed statics: %d)"
              % (tuple(cur[k]["total"] for k in ("statics", "global_uses", "accessor_uses", "refs")) + (len(allowed),)))
        print("by crate (statics/uses):", {c: (cur["statics"]["by_crate"].get(c, 0), cur["global_uses"]["by_crate"].get(c, 0))
                                          for c in sorted(set(cur["statics"]["by_crate"]) | set(cur["global_uses"]["by_crate"]))})
    if stale and (a.check or a.write_baseline):
        print("stale allow-list entries (no such static):")
        for k in stale:
            print("  %s %s" % k)
        return 1
    return _gate(a, cur)


def _gate(a, cur):
    base = None
    if os.path.exists(a.baseline):
        with open(a.baseline, encoding="utf-8") as f:
            base = json.load(f)
    if a.write_baseline:
        if base:
            msgs = compare(base, cur, per_file=False)
            if msgs:
                print("refusing to raise the baseline:\n  " + "\n  ".join(msgs[:20]))
                return 1
        hist = (base or {}).get("history", [])
        doc = dict(schema="globals-baseline/1", history=hist, note="ratchet: only goes down; regenerate with scripts/appstate/globals_census.py --write-baseline", **cur)
        with open(a.baseline, "w", encoding="utf-8", newline="\n") as f:
            json.dump(doc, f, indent=1)
            f.write("\n")
        print("baseline written:", a.baseline)
        return 0
    if a.check:
        if base is None:
            print("no baseline at", a.baseline)
            return 1
        msgs = compare(base, cur)
        if msgs:
            print("globals ratchet violated:\n  " + "\n  ".join(msgs[:40]))
            return 1
        print("globals ratchet ok")
    return 0


if __name__ == "__main__":
    sys.exit(main())
