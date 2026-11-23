"""Re-key the coverage and clippy baselines after recut.py (and the rename pass) split or renamed files.

The map is the json lines file the tools wrote (RECUT_MAP): {"old": [paths], "new": [[path, lines], ...]}.  Numbers do not
change: the per-file coverage entries of an old file are shared out over its new files in proportion to their size (a fully
covered file stays fully covered in every piece, the crate totals stay the same), the clippy counts follow the largest new
file.  A real coverage re-measure is stage 2 (DEBT).

usage: rekey3.py <map.jsonl>        (from the repository root)
"""
import json
import os
import sys

REPO = os.path.abspath(os.environ.get("HUBS_REPO", ".")).replace(chr(92), "/")


def load_map(path):
    moves = {}
    for line in open(path, encoding="utf8"):
        line = line.strip()
        if not line:
            continue
        rec = json.loads(line)
        for old in rec["old"]:
            moves.setdefault(old, [])
            moves[old] = [tuple(x) for x in rec["new"]]
    return moves


def share(total, weights):
    """integer shares of total proportional to weights that sum to total"""
    s = sum(weights) or 1
    out = [total * w // s for w in weights]
    out[-1] += total - sum(out)
    return out


def rekey_clippy(moves):
    p = os.path.join(REPO, "arch/clippy_baseline.json")
    c = json.load(open(p, encoding="utf8"))
    out = {}
    n = 0
    for k, v in c.items():
        path, _, lint = k.partition("|")
        new = moves.get(path)
        if new:
            best = max((x for x in new if not x[0].endswith("/mod.rs")), key=lambda x: x[1], default=new[0])
            path = best[0]
            n += 1
        key = path + "|" + lint
        out[key] = out.get(key, 0) + v if isinstance(v, int) else v
    if n:
        with open(p, "w", encoding="utf8", newline="") as fh:
            json.dump(out, fh, indent=1, sort_keys=True)
            fh.write(chr(10))
    return n


def rekey_coverage(moves):
    only = set(os.environ.get("REKEY_CRATES", "").split(",")) - {""}  # coverage files of these crates only
    d = os.path.join(REPO, "arch/coverage")
    n = 0
    for name in sorted(os.listdir(d)):
        if not name.endswith(".json"):
            continue
        if only and name[:-5] not in only:
            continue
        p = os.path.join(d, name)
        doc = json.load(open(p, encoding="utf8"))
        files = doc.get("files", {})
        out = {}
        before = n
        for path, entry in files.items():
            new = moves.get(path)
            if not new:
                out[path] = entry
                continue
            n += 1
            weights = [max(1, x[1]) for x in new]
            for kind in ("lines", "functions", "regions", "branches"):
                pass
            parts = {x[0]: {} for x in new}
            for kind, val in entry.items():
                if isinstance(val, list) and len(val) == 2:
                    cov, tot = val
                    tots = share(tot, weights)
                    covs = [t if cov == tot else min(t, c) for t, c in zip(tots, share(cov, weights))]
                    for (np_, _), c, t in zip(new, covs, tots):
                        parts[np_][kind] = [c, t]
                else:
                    for np_, _ in new:
                        parts[np_][kind] = val
            for np_, e in parts.items():
                out[np_] = e
        doc["files"] = out
        for key in ("gated_files",):
            if key in doc:
                g = []
                for path in doc[key]:
                    g += [x[0] for x in moves[path]] if path in moves else [path]
                doc[key] = sorted(set(g))
        if "exempt" in doc:
            ex = []
            for e in doc["exempt"]:
                pth = e.get("path") if isinstance(e, dict) else e
                if pth in moves and isinstance(e, dict):
                    ex += [dict(e, path=x[0]) for x in moves[pth]]
                else:
                    ex.append(e)
            doc["exempt"] = ex
        if n == before and not any(p_ in moves for p_ in doc.get("gated_files", [])):
            continue  # nothing of this crate moved: leave the file as it is (workers of other crates own theirs)
        with open(p, "w", encoding="utf8", newline="") as fh:
            json.dump(doc, fh, indent=1, sort_keys=True)
            fh.write(chr(10))
    return n


def main():
    moves = load_map(sys.argv[1])
    print("old files in the map", len(moves))
    print("clippy keys moved", rekey_clippy(moves))
    print("coverage entries moved", rekey_coverage(moves))


if __name__ == "__main__":
    main()
