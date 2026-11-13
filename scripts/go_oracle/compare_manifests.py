"""Structural diff of two manifest.py outputs. Usage: compare_manifests.py a.json b.json. Prints one line per difference."""
import json
import sys

a = json.load(open(sys.argv[1], encoding="utf-8"))
b = json.load(open(sys.argv[2], encoding="utf-8"))
n = 0


def short(x):
    s = json.dumps(x, ensure_ascii=False)
    return s if len(s) < 160 else s[:157] + "..."


def keyed(lst):
    """Align lists of version entries by (Key, VersionId) instead of by position."""
    if lst and all(isinstance(e, dict) and "Key" in e and "VersionId" in e for e in lst):
        return {"%s@%s%s" % (e["Key"], e["VersionId"], "" if e.get("kind", "v") == "v" else "(dm)"): e for e in lst}
    return None


def walk(x, y, path):
    global n
    if isinstance(x, list) and isinstance(y, list):
        kx, ky = keyed(x), keyed(y)
        if kx is not None and ky is not None:
            x, y = kx, ky
    if isinstance(x, dict) and isinstance(y, dict):
        for k in sorted(set(x) | set(y)):
            if k not in x:
                print("ONLY-B %s/%s = %s" % (path, k, short(y[k]))); n += 1
            elif k not in y:
                print("ONLY-A %s/%s = %s" % (path, k, short(x[k]))); n += 1
            else:
                walk(x[k], y[k], path + "/" + k)
    elif isinstance(x, list) and isinstance(y, list):
        if len(x) != len(y):
            print("LEN %s: %d vs %d" % (path, len(x), len(y))); n += 1
        for i, (p, q) in enumerate(zip(x, y)):
            key = ""
            if isinstance(p, dict) and "Key" in p:
                key = "[%s@%s]" % (p.get("Key"), p.get("VersionId", "")[:8])
            walk(p, q, "%s%s" % (path, key or "[%d]" % i))
    elif x != y:
        print("DIFF %s: A=%s B=%s" % (path, short(x), short(y))); n += 1


walk(a, b, "")
print("TOTAL differences: %d" % n)
