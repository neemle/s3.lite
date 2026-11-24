#!/usr/bin/env python3
"""List what is NOT covered in a full `cargo llvm-cov --branch report --json` export, per source file.

    python scripts/cov_gaps.py .check/cov/s3lite-sio.json[.gz] [--file REGEX] [--summary]

For every file: uncovered lines, and per function group (all monomorphic instances of one source function are one group,
the best instance counts, as the llvm-cov summary does): functions that never ran, regions and branch sides with a zero
count in the best instance.  `--summary` prints one line per file (lines/functions/regions/branches uncovered).
"""
import argparse
import collections
import gzip
import json
import re
import sys


def load(path):
    opener = gzip.open if path.endswith(".gz") else open
    with opener(path, "rt", encoding="utf-8") as f:
        return json.load(f)


def groups(doc):
    """-> {(file, line, col): [function, ...]} for the functions of the export (first region names the group)."""
    out = collections.defaultdict(list)
    for block in doc["data"]:
        # the `functions` section ignores --ignore-filename-regex: only files of the `files` section are reported
        wanted = {ent["filename"] for ent in block["files"]}
        for fn in block.get("functions", []):
            files = fn["filenames"]
            if not fn["regions"]:
                continue
            first = fn["regions"][0]
            key = (files[first[5]], first[0], first[1])
            if key[0] in wanted:
                out[key].append(fn)
    return out


_SRC = {}


def snippet(file, line_s, col_s, line_e, col_e):
    """The source text of a region (the export names container paths: /work/x is x under the current directory)."""
    rel = file[len("/work/"):] if file.startswith("/work/") else file
    if rel not in _SRC:
        try:
            with open(rel, encoding="utf-8") as f:
                _SRC[rel] = f.read().splitlines()
        except OSError:
            _SRC[rel] = []
    lines = _SRC[rel]
    if not lines or line_s > len(lines):
        return ""
    if line_s == line_e:
        return lines[line_s - 1].encode("utf-8")[col_s - 1:col_e - 1].decode("utf-8", "replace")
    return lines[line_s - 1].encode("utf-8")[col_s - 1:].decode("utf-8", "replace") + " ..."


def zero_regions(fn):
    files = fn["filenames"]
    res = []
    for r in fn["regions"]:
        line_s, col_s, line_e, col_e, count, file_id, _exp, kind = r[:8]
        if kind == 0 and count == 0:
            res.append((files[file_id], line_s, col_s, line_e, col_e))
    return res


def zero_branches(fn):
    files = fn["filenames"]
    res = []
    for b in fn.get("branches", []):
        line_s, col_s, line_e, col_e, tc, fc, file_id = b[:7]
        if tc == 0 or fc == 0:
            res.append((files[file_id], line_s, col_s, "true" if tc == 0 else "", "false" if fc == 0 else ""))
    return res


def best(instances):
    def score(fn):
        return (sum(1 for r in fn["regions"] if r[7] == 0 and r[4] > 0), sum(1 for b in fn.get("branches", []) if b[4] > 0) + sum(1 for b in fn.get("branches", []) if b[5] > 0))
    return max(instances, key=score)


def uncovered_lines(entry):
    """Lines that hold code and whose count is zero (llvm-cov's own rule: the max of the wrapping segment and of the region
    entries that start on the line)."""
    segs = entry["segments"]
    starts = collections.defaultdict(list)
    for seg in segs:
        starts[seg[0]].append(seg)
    counts = {}
    wrapped = None  # (count, is_gap) of the last segment seen before the line
    last = segs[-1][0] if segs else 0
    for line in range(1, last + 1):
        cand = []
        if wrapped is not None and wrapped[0] is not None and not wrapped[1]:
            cand.append(wrapped[0])
        for seg in starts.get(line, []):
            if seg[3] and seg[4]:
                cand.append(seg[2])
        if cand:
            counts[line] = max(cand)
        if line in starts:
            seg = starts[line][-1]
            wrapped = (seg[2] if seg[3] else None, bool(seg[5]))
    return sorted(line for line, count in counts.items() if count == 0)


def gap_sets(doc, pat):
    """-> {file: {"lines": set, "regions": set, "branches": set, "fns": set}} of what is zero in the best instances."""
    out = collections.defaultdict(lambda: {"lines": set(), "regions": set(), "branches": set(), "fns": set()})
    for key, inst in groups(doc).items():
        b = best(inst)
        for r in zero_regions(b):
            if not pat or pat.search(r[0]):
                out[r[0]]["regions"].add((r[1], r[2], r[3], r[4]))
        for r in zero_branches(b):
            if not pat or pat.search(r[0]):
                for side in (r[3], r[4]):
                    if side:
                        out[r[0]]["branches"].add((r[1], r[2], side))
        if b["count"] == 0 and (not pat or pat.search(key[0])):
            out[key[0]]["fns"].add((key[1], key[2]))
    for block in doc["data"]:
        for ent in block["files"]:
            if pat and not pat.search(ent["filename"]):
                continue
            out[ent["filename"]]["lines"] = set(uncovered_lines(ent))
    return out


def against(own, union, pat):
    """What the union run leaves uncovered and this (own) run does not cover either."""
    a, u = gap_sets(own, pat), gap_sets(union, pat)
    total = 0
    for fn in sorted(u):
        if re.search(r"(^|/)[^/]*_tests?/", fn):
            continue
        left = {k: u[fn][k] & a[fn][k] if fn in a else u[fn][k] for k in u[fn]}
        if not any(left.values()):
            continue
        total += sum(len(v) for v in left.values())
        print("== %s: lines %d fns %d regions %d branches %d still open" % (fn, len(left["lines"]), len(left["fns"]), len(left["regions"]), len(left["branches"])))
        if left["lines"]:
            print("   lines:", " ".join(map(str, sorted(left["lines"]))))
        for k in ("fns", "regions", "branches"):
            for item in sorted(left[k]):
                print("   %s: %s" % (k, ":".join(map(str, item))))
    print("open gaps of the union run still open: %d" % total)


def main(argv=None):
    ap = argparse.ArgumentParser()
    ap.add_argument("json")
    ap.add_argument("--against", help="union export: list only its gaps that this export does not cover")
    ap.add_argument("--file", default="")
    ap.add_argument("--summary", action="store_true")
    args = ap.parse_args(argv)
    doc = load(args.json)
    pat = re.compile(args.file) if args.file else None
    if args.against:
        against(doc, load(args.against), pat)
        return 0
    byfile = collections.defaultdict(lambda: {"fn": [], "reg": [], "br": []})
    for key, inst in groups(doc).items():
        b = best(inst)
        name = b["name"]
        for r in zero_regions(b):
            byfile[r[0]]["reg"].append((r[1], r[2], r[3], r[4], name))
        for r in zero_branches(b):
            byfile[r[0]]["br"].append((r[1], r[2], r[3] + r[4], name))
        if b["count"] == 0:
            byfile[key[0]]["fn"].append((key[1], name))
    for block in doc["data"]:
        for ent in block["files"]:
            fn = ent["filename"]
            if pat and not pat.search(fn):
                continue
            if re.search(r"(^|/)[^/]*_tests?/", fn):
                continue
            s = ent["summary"]
            lines = uncovered_lines(ent)
            g = byfile.get(fn, {"fn": [], "reg": [], "br": []})
            unc = (s["lines"]["count"] - s["lines"]["covered"], s["functions"]["count"] - s["functions"]["covered"],
                   s["regions"]["count"] - s["regions"]["covered"], s["branches"]["count"] - s["branches"]["covered"])
            if not any(unc) and not lines:
                continue
            if args.summary:
                print("%4d %4d %4d %4d  %s" % (unc + (fn,)))
                continue
            print("== %s  lines %d functions %d regions %d branches %d" % ((fn,) + unc))
            if lines:
                print("   lines:", " ".join(map(str, lines)))
            for line, name in sorted(g["fn"]):
                print("   fn never ran: %d %s" % (line, name))
            for line, col, le, ce, _name in sorted(set(g["reg"])):
                print("   region zero: %d:%d-%d:%d  %r" % (line, col, le, ce, snippet(fn, line, col, le, ce)[:70]))
            for line, col, side, _name in sorted(set(g["br"])):
                print("   branch zero (%s): %d:%d  %r" % (side, line, col, snippet(fn, line, col, line, col + 40)[:60]))


if __name__ == "__main__":
    sys.exit(main())
