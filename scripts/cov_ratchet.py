#!/usr/bin/env python3
"""Per-crate coverage ratchet (DOS-78, rulebook 702.1: 100% unit lines/functions/branches, 100% integration).

Input is the JSON of `cargo llvm-cov --json --summary-only` (see scripts/cov_run.sh); every file in it is attributed
to a (future) crate through arch/coverage/crate_map.toml.  The per-crate baseline lives in arch/coverage/<crate>.json:

    {"schema": "cov-baseline/1", "crate": "s3lite-sio", "gate": null,        # or 100 = hard gate, baseline ignored
     "lines": {"covered": 405, "total": 417, "percent": 97.12, "uncovered": 12},   # also functions, regions, branches
     "files": {"src/sio/part_01_version20.rs": {"lines": [190, 200], "functions": [..], "regions": [..], "branches": [..]}},
     "exempt": [{"path": "src/sio/mod.rs", "reason": "only an inline cfg(test) module"}],
     "inline_test_modules": 1, "unwrap_expect": 14, "tool": "cargo-llvm-cov 0.9.1", "mode": "slice", "measured": "2026-11-14"}

check   fails (exit 1) when, for a crate with a baseline: a metric's covered ratio dropped, its uncovered count rose, a
        file absent from the baseline is below 100%, or the inline `#[cfg(test)] mod {}` / unwrap+expect counts rose.
        A crate with gate=100 fails on ANY uncovered line/function/region (branches when measured).  Always prints the
        gap to 100%.  `branches` is 0/0 on stable rustc (llvm branch coverage needs nightly): reported as n/a and only
        an error under --require-branches.
update  writes the baseline from a measurement; refuses to lower it unless --force.
update-files  merges the measurement of the files that match --match into the per-file entries of the baseline (the
        crate totals are the sums of the entries), refuses to lower an entry unless --force; --gate puts the matching files
        that are at 100% into `gated_files`, which `check` then holds at 100% lines, functions, regions and branches.
gate    switches a crate to gate=100 (only when its baseline is already 100%, unless --force) or back (off).
status  one line per crate: percentages, uncovered counts, GATE=100 flag; EXEMPT crates with their reason; crates of the map without a baseline.
Exempt crates: `coverage = "exempt"` + `reason = "..."` in the crate's arch/coverage/crate_map.toml entry holds a crate out of the
        gate (check prints EXEMPT, update writes nothing, gate / update-files refuse); owner decision 2026-12-04 for the
        thin third-party SDK adapters (s3lite-notify-adapters).
attribute  per-crate totals of a whole-crate measurement (what update would write).

    python scripts/cov_ratchet.py check .check/cov/s3lite-sio.summary.json --crate s3lite-sio
    python scripts/cov_ratchet.py update .check/cov/s3lite-sio.summary.json --crate s3lite-sio
    python scripts/cov_ratchet.py status
"""
import argparse
import datetime
import json
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cov_lib  # noqa: E402

KINDS = cov_lib.KINDS
SCHEMA = "cov-baseline/1"
FILE_KINDS = ("lines", "functions", "regions", "branches")


# ----------------------------------------------------------------------------- source scans (inline tests, unwrap)
_CHAR_LIT = re.compile(r"'(\\.[^']*|[^\\'])'")


def _blank_noise(src):
    """Replace comments and string/char literal contents by spaces (keeps length, braces and newlines intact)."""
    out = []
    i, n = 0, len(src)
    while i < n:
        c = src[i]
        two = src[i:i + 2]
        if two == "//":
            j = src.find("\n", i)
            j = n if j < 0 else j
            out.append(" " * (j - i))
            i = j
        elif two == "/*":
            depth, j = 1, i + 2
            while j < n and depth:
                if src[j:j + 2] == "/*":
                    depth += 1
                    j += 2
                elif src[j:j + 2] == "*/":
                    depth -= 1
                    j += 2
                else:
                    j += 1
            out.append("".join(ch if ch == "\n" else " " for ch in src[i:j]))
            i = j
        elif c == "r" and re.match(r'r#*"', src[i:i + 8]):
            hashes = len(re.match(r"r(#*)", src[i:]).group(1))
            end = '"' + "#" * hashes
            j = src.find(end, i + 2 + hashes)
            j = n if j < 0 else j + len(end)
            out.append("".join(ch if ch == "\n" else " " for ch in src[i:j]))
            i = j
        elif c == '"':
            j = i + 1
            while j < n and src[j] != '"':
                j += 2 if src[j] == "\\" else 1
            j = min(j + 1, n)
            out.append('"' + "".join(ch if ch == "\n" else " " for ch in src[i + 1:j - 1]) + '"')
            i = j
        elif c == "'" and _CHAR_LIT.match(src[i:i + 12]):
            j = i + _CHAR_LIT.match(src[i:i + 12]).end()
            out.append("'" + " " * (j - i - 2) + "'")
            i = j
        else:
            out.append(c)
            i += 1
    return "".join(out)


_CFG_TEST_MOD = re.compile(r"#\[cfg\(test\)\]\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+\w+\s*\{")


def split_test_blocks(src):
    """-> (production_text, n_inline_test_modules).  Inline `#[cfg(test)] mod x { .. }` bodies are cut out."""
    clean = _blank_noise(src)
    keep, last, count = [], 0, 0
    for m in _CFG_TEST_MOD.finditer(clean):
        if m.start() < last:
            continue
        depth, j = 1, m.end()
        while j < len(clean) and depth:
            depth += {"{": 1, "}": -1}.get(clean[j], 0)
            j += 1
        keep.append(clean[last:m.start()])
        last = j
        count += 1
    keep.append(clean[last:])
    return "".join(keep), count


def scan_sources(repo_root, rel_files):
    """-> (inline_test_modules, unwrap_expect) over the given repo-relative files (missing files are skipped)."""
    inline = unwrap = 0
    for rel in rel_files:
        path = os.path.join(repo_root, rel)
        if not os.path.isfile(path):
            continue
        with open(path, encoding="utf-8", errors="replace") as f:
            prod, n = split_test_blocks(f.read())
        inline += n
        unwrap += len(re.findall(r"\.unwrap\(\)|\.expect\(", prod))
    return inline, unwrap


# ----------------------------------------------------------------------------- baseline file
def baseline_path(base_dir, crate):
    return os.path.join(base_dir, crate + ".json")


def load_baseline(base_dir, crate):
    p = baseline_path(base_dir, crate)
    if not os.path.isfile(p):
        return None
    with open(p, encoding="utf-8") as f:
        return json.load(f)


def kind_doc(k):
    c, t = k["covered"], k["total"]
    return {"covered": c, "total": t, "percent": round(cov_lib.percent(c, t), 4) if t else None, "uncovered": t - c}


def make_baseline(crate, totals, per_file, old=None, tool="", mode="", exempt=None, scans=(0, 0)):
    doc = {"schema": SCHEMA, "crate": crate, "gate": (old or {}).get("gate")}
    if (old or {}).get("gated_files"):
        doc["gated_files"] = old["gated_files"]
    for k in KINDS:
        doc[k] = kind_doc(totals[k])
    doc["files"] = {rel: {k: [kinds[k]["covered"], kinds[k]["total"]] for k in FILE_KINDS} for rel, kinds in sorted(per_file.items())}
    doc["exempt"] = exempt if exempt is not None else (old or {}).get("exempt", [])
    doc["inline_test_modules"], doc["unwrap_expect"] = scans
    doc["tool"], doc["mode"] = tool, mode
    doc["measured"] = datetime.date.today().isoformat()
    return doc


def write_baseline(base_dir, doc):
    os.makedirs(base_dir, exist_ok=True)
    with open(baseline_path(base_dir, doc["crate"]), "w", encoding="utf-8", newline="\n") as f:
        text = json.dumps(doc, indent=1, sort_keys=False)
        f.write(re.sub(r"\[\s+(\d+),\s+(\d+)\s+\]", r"[\1, \2]", text) + "\n")


# ----------------------------------------------------------------------------- comparison
def fmt_kind(name, k, base=None):
    c, t = k["covered"], k["total"]
    if t == 0:
        return "  %-9s n/a (0 measured%s)" % (name, "; stable rustc has no branch coverage" if name == "branches" else "")
    pct = cov_lib.percent(c, t)
    s = "  %-9s %7.2f%%  (%d/%d)  uncovered %d  gap to 100: %.2f pp" % (name, pct, c, t, t - c, 100.0 - pct)
    if base and base["total"]:
        s += "  [baseline %.2f%%]" % cov_lib.percent(base["covered"], base["total"])
    return s


def compare(base, totals, per_file, scans=None, require_branches=False):
    """-> (failures, notes) of a measurement against a baseline document."""
    fails, notes = [], []
    gate = base.get("gate")
    for k in KINDS:
        cur = totals[k]
        old = {"covered": base[k]["covered"], "total": base[k]["total"]} if k in base else {"covered": 0, "total": 0}
        if k == "branches" and cur["total"] == 0:
            if gate == 100 and require_branches:
                fails.append("branches: no branch data (needs nightly `cargo llvm-cov --branch`); cannot prove 100%")
            continue
        unc_now, unc_old = cur["total"] - cur["covered"], old["total"] - old["covered"]
        if gate == 100:
            if unc_now:
                fails.append("%s: gate=100 but %d of %d uncovered" % (k, unc_now, cur["total"]))
            continue
        if old["total"] == 0:
            notes.append("%s: no baseline data yet (run update)" % k)
            continue
        if cur["total"] and cur["covered"] * old["total"] < old["covered"] * cur["total"]:
            fails.append("%s: coverage dropped %.2f%% -> %.2f%%" % (k, cov_lib.percent(old["covered"], old["total"]), cov_lib.percent(cur["covered"], cur["total"])))
        if unc_now > unc_old:
            fails.append("%s: uncovered rose %d -> %d" % (k, unc_old, unc_now))
    base_files = base.get("files", {})
    for rel, kinds in sorted(per_file.items()):
        if rel in base_files:
            continue
        low = [k for k in FILE_KINDS if kinds[k]["total"] and kinds[k]["covered"] < kinds[k]["total"]]
        if low and gate != 100:
            fails.append("new file %s below 100%% (%s)" % (rel, ", ".join("%s %d/%d" % (k, kinds[k]["covered"], kinds[k]["total"]) for k in low)))
    for rel in sorted(set(base_files) - set(per_file)):
        notes.append("file no longer measured: %s (removed? run update)" % rel)
    for rel in base.get("gated_files", []):
        kinds = per_file.get(rel)
        if kinds is None:
            fails.append("gated file %s is not measured" % rel)
            continue
        for k in FILE_KINDS:
            if kinds[k]["covered"] < kinds[k]["total"]:
                fails.append("gated file %s: %s %d of %d covered" % (rel, k, kinds[k]["covered"], kinds[k]["total"]))
    if scans is not None:
        for key, label, idx in (("inline_test_modules", "inline #[cfg(test)] mod blocks", 0), ("unwrap_expect", "unwrap()/expect() in production code", 1)):
            if key in base and scans[idx] > base[key]:
                fails.append("%s rose %d -> %d" % (label, base[key], scans[idx]))
    return fails, notes


def top_uncovered(per_file, n):
    rows = []
    for rel, kinds in per_file.items():
        u = {k: kinds[k]["total"] - kinds[k]["covered"] for k in ("lines", "functions", "regions")}
        if any(u.values()):
            rows.append((u["lines"], u["functions"], u["regions"], rel))
    rows.sort(reverse=True)
    return rows[:n]


# ----------------------------------------------------------------------------- commands
def _load_measure(args, crate_map):
    files = cov_lib.read_export(args.json, args.repo_root)
    return files


def _crates_in(files, crate_map):
    return sorted({c for c in (crate_map.crate_of(f) for f in files) if c})


def cmd_check(args, out=sys.stdout):
    cmap = cov_lib.CrateMap.load(args.map)
    files = cov_lib.read_export(args.json, args.repo_root)
    crates = args.crate or _crates_in(files, cmap)
    status = 0
    for crate in crates:
        reason = cmap.exempt_reason(crate)
        if reason:
            print("crate %s  [EXEMPT]  %s" % (crate, reason), file=out)
            continue
        base = load_baseline(args.baseline_dir, crate)
        exempt = [e["path"] for e in (base or {}).get("exempt", [])]
        totals, per_file = cov_lib.aggregate(files, cmap, crate, exempt)
        if not per_file:
            print("crate %s: no measured files in %s" % (crate, args.json), file=out)
            status = max(status, 1 if args.crate else 0)
            continue
        scans = scan_sources(args.repo_root, per_file) if os.path.isdir(os.path.join(args.repo_root, "src")) else None
        gate = (base or {}).get("gate")
        print("crate %s  [%s]  %d files%s" % (crate, "GATE=100" if gate == 100 else "ratchet", len(per_file), "" if base else "  (no baseline)"), file=out)
        for k in KINDS:
            print(fmt_kind(k, totals[k], (base or {}).get(k)), file=out)
        if scans:
            print("  inline #[cfg(test)] mod blocks: %d, unwrap()/expect() in production code: %d" % scans, file=out)
        for u in top_uncovered(per_file, args.top):
            print("    uncovered lines %-4d functions %-3d regions %-4d %s" % u, file=out)
        if base is None:
            if args.allow_missing:
                print("  NOTE no baseline arch/coverage/%s.json (allowed)" % crate, file=out)
            else:
                print("  FAIL no baseline arch/coverage/%s.json: run `cov_ratchet.py update --crate %s`" % (crate, crate), file=out)
                status = 1
            continue
        fails, notes = compare(base, totals, per_file, scans, args.require_branches)
        for n in notes:
            print("  note: " + n, file=out)
        for f in fails:
            print("  FAIL " + f, file=out)
        if fails:
            status = 1
        else:
            print("  OK", file=out)
    return status


def cmd_update(args, out=sys.stdout):
    cmap = cov_lib.CrateMap.load(args.map)
    reason = cmap.exempt_reason(args.crate)
    if reason:
        print("crate %s is EXEMPT from the coverage gate (%s): no baseline is written" % (args.crate, reason), file=out)
        return 0
    files = cov_lib.read_export(args.json, args.repo_root)
    old = load_baseline(args.baseline_dir, args.crate)
    exempt = list((old or {}).get("exempt", []))
    for e in args.exempt or []:
        path, _, reason = e.partition("=")
        if not reason.strip():
            print("--exempt PATH=REASON needs a reason", file=out)
            return 2
        exempt = [x for x in exempt if x["path"] != path] + [{"path": path, "reason": reason.strip()}]
    totals, per_file = cov_lib.aggregate(files, cmap, args.crate, [e["path"] for e in exempt])
    if not per_file:
        print("no files of crate %s in %s" % (args.crate, args.json), file=out)
        return 2
    scans = scan_sources(args.repo_root, per_file)
    doc = make_baseline(args.crate, totals, per_file, old, args.tool, args.mode, exempt, scans)
    if old and not args.force:
        fails, _ = compare(dict(old, gate=None), totals, per_file, scans)
        fails = [f for f in fails if not f.startswith("new file")]
        if fails:
            print("refusing to lower the baseline of %s (use --force):" % args.crate, file=out)
            for f in fails:
                print("  " + f, file=out)
            return 1
    write_baseline(args.baseline_dir, doc)
    print("wrote %s" % baseline_path(args.baseline_dir, args.crate), file=out)
    for k in KINDS:
        print(fmt_kind(k, totals[k]), file=out)
    return 0


def cmd_update_files(args, out=sys.stdout):
    cmap = cov_lib.CrateMap.load(args.map)
    if cmap.exempt_reason(args.crate):
        print("crate %s is EXEMPT from the coverage gate: no baseline entries" % args.crate, file=out)
        return 2
    files = cov_lib.read_export(args.json, args.repo_root)
    old = load_baseline(args.baseline_dir, args.crate)
    if old is None:
        print("no baseline for %s: run update first" % args.crate, file=out)
        return 2
    exempt = [e["path"] for e in old.get("exempt", [])]
    _, per_file = cov_lib.aggregate(files, cmap, args.crate, exempt)
    wanted = re.compile(args.match)
    doc = dict(old)
    entries = dict(old.get("files", {}))
    refused = []
    for rel, kinds in sorted(per_file.items()):
        if not wanted.search(rel):
            continue
        fresh = {k: [kinds[k]["covered"], kinds[k]["total"]] for k in FILE_KINDS}
        before = entries.get(rel)
        if before and not args.force:
            lowered = [k for k in FILE_KINDS if before[k][1] and fresh[k][1] and fresh[k][0] * before[k][1] < before[k][0] * fresh[k][1]]
            if lowered:
                refused.append("%s: uncovered rose in %s" % (rel, ", ".join(lowered)))
                continue
        entries[rel] = fresh
    if refused:
        print("refusing to lower entries (use --force):", file=out)
        for line in refused:
            print("  " + line, file=out)
        return 1
    doc["files"] = dict(sorted(entries.items()))
    for k in KINDS:
        covered = sum(entry[k][0] for entry in entries.values())
        total = sum(entry[k][1] for entry in entries.values())
        doc[k] = kind_doc({"covered": covered, "total": total})
    if args.gate:
        gated = set(doc.get("gated_files", []))
        for rel in sorted(entries):
            if wanted.search(rel) and all(entries[rel][k][0] == entries[rel][k][1] for k in FILE_KINDS):
                gated.add(rel)
        doc["gated_files"] = sorted(gated)
    doc["measured"] = datetime.date.today().isoformat()
    write_baseline(args.baseline_dir, doc)
    matched = [rel for rel in entries if wanted.search(rel)]
    print("wrote %s: %d entries merged, %d gated files" % (baseline_path(args.baseline_dir, args.crate), len(matched), len(doc.get("gated_files", []))), file=out)
    return 0


def cmd_gate(args, out=sys.stdout):
    if cov_lib.CrateMap.load(args.map).exempt_reason(args.crate):
        print("crate %s is EXEMPT from the coverage gate: it has no gate to switch" % args.crate, file=out)
        return 2
    base = load_baseline(args.baseline_dir, args.crate)
    if base is None:
        print("no baseline for %s" % args.crate, file=out)
        return 2
    if args.value == "off":
        base["gate"] = None
    else:
        short = [k for k in KINDS if base[k]["total"] and base[k]["covered"] < base[k]["total"]]
        if short and not args.force:
            print("%s is not at 100%% (%s): refusing gate=100 (use --force)" % (args.crate, ", ".join(short)), file=out)
            return 1
        base["gate"] = 100
    write_baseline(args.baseline_dir, base)
    print("%s gate=%s" % (args.crate, base["gate"]), file=out)
    return 0


def cmd_status(args, out=sys.stdout):
    cmap = cov_lib.CrateMap.load(args.map)
    have = {}
    if os.path.isdir(args.baseline_dir):
        for fn in sorted(os.listdir(args.baseline_dir)):
            if fn.endswith(".json"):
                with open(os.path.join(args.baseline_dir, fn), encoding="utf-8") as f:
                    d = json.load(f)
                if d.get("schema") == SCHEMA:
                    have[d["crate"]] = d
    print("%-22s %-9s %8s %9s %8s %9s  %s" % ("crate", "gate", "lines", "functions", "regions", "uncovered", "measured"), file=out)
    for crate, d in sorted(have.items()):
        unc = d["lines"]["uncovered"] + d["functions"]["uncovered"] + d["regions"]["uncovered"]
        pct = [cov_lib.percent(d[k]["covered"], d[k]["total"]) for k in ("lines", "functions", "regions")]
        print("%-22s %-9s %7.2f%% %8.2f%% %7.2f%% %9d  %s" % (crate, "GATE=100" if d.get("gate") == 100 else "ratchet", pct[0], pct[1], pct[2], unc, d.get("measured", "")), file=out)
    exempt = {c: cmap.exempt_reason(c) for c in sorted(cmap.crates) if cmap.exempt_reason(c)}
    for crate, reason in exempt.items():
        print("%-22s %-9s %s" % (crate, "EXEMPT", reason), file=out)
    missing = [c for c in sorted(cmap.crates) if c not in have and c not in exempt]
    if missing:
        print("no baseline yet (%d): %s" % (len(missing), " ".join(missing)), file=out)
    return 0


def cmd_attribute(args, out=sys.stdout):
    cmap = cov_lib.CrateMap.load(args.map)
    files = cov_lib.read_export(args.json, args.repo_root)
    print("%-22s %6s %8s %9s %8s" % ("crate", "files", "lines", "functions", "regions"), file=out)
    for crate in _crates_in(files, cmap):
        totals, per_file = cov_lib.aggregate(files, cmap, crate)
        pct = [cov_lib.percent(totals[k]["covered"], totals[k]["total"]) for k in ("lines", "functions", "regions")]
        print("%-22s %6d %7.2f%% %8.2f%% %7.2f%%" % (crate, len(per_file), *pct), file=out)
    return 0


def build_parser():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--baseline-dir", default=cov_lib.COVERAGE_DIR)
    ap.add_argument("--map", default=cov_lib.CRATE_MAP)
    ap.add_argument("--repo-root", default=cov_lib.ROOT)
    sub = ap.add_subparsers(dest="cmd", required=True)
    c = sub.add_parser("check")
    c.add_argument("json")
    c.add_argument("--crate", action="append")
    c.add_argument("--allow-missing", action="store_true")
    c.add_argument("--require-branches", action="store_true")
    c.add_argument("--top", type=int, default=5)
    u = sub.add_parser("update")
    u.add_argument("json")
    u.add_argument("--crate", required=True)
    u.add_argument("--force", action="store_true")
    u.add_argument("--exempt", action="append", help="PATH=REASON (repeatable; path stem excluded from the numbers)")
    u.add_argument("--tool", default="")
    u.add_argument("--mode", default="")
    uf = sub.add_parser("update-files")
    uf.add_argument("json")
    uf.add_argument("--crate", required=True)
    uf.add_argument("--match", required=True, help="regex over the repo-relative paths of the files to merge")
    uf.add_argument("--gate", action="store_true")
    uf.add_argument("--force", action="store_true")
    g = sub.add_parser("gate")
    g.add_argument("--crate", required=True)
    g.add_argument("value", choices=["100", "off"])
    g.add_argument("--force", action="store_true")
    sub.add_parser("status")
    a = sub.add_parser("attribute")
    a.add_argument("json")
    return ap


def main(argv=None):
    args = build_parser().parse_args(argv)
    fn = {"check": cmd_check, "update": cmd_update, "update-files": cmd_update_files, "gate": cmd_gate, "status": cmd_status, "attribute": cmd_attribute}[args.cmd]
    return fn(args)


if __name__ == "__main__":
    sys.exit(main())
