"""feat_compare.py a.json b.json: structural diff of two feature records after masking volatile values
(uuids, timestamps, request ids, hex digests of random material). Exit 1 when different."""
import json
import re
import sys

MASKS = [
    (re.compile(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}"), "<uuid>"),
    (re.compile(r"(replicate|expire|keyrotate)-[A-Za-z0-9]+:-?\d+"), r"\1-<jobid>"),
    (re.compile(r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(\.\d+)?(Z|[+-]\d\d:\d\d)"), "<time>"),
    (re.compile(r"\w{3}, \d\d \w{3} \d{4} \d\d:\d\d:\d\d GMT"), "<httptime>"),
    (re.compile(r"\d{4}-\d\d-\d\d \d\d:\d\d:\d\d(\.\d+)?"), "<time>"),
    (re.compile(r"\b1[0-9]{9}(\.\d+)?\b"), "<epoch>"),
]


def mask(v):
    if isinstance(v, str):
        for rx, rep in MASKS:
            v = rx.sub(rep, v)
        return v
    if isinstance(v, list):
        return [mask(x) for x in v]
    if isinstance(v, dict):
        return {k: mask(x) for k, x in v.items()}
    return v


def walk(a, b, path, out):
    if type(a) != type(b):
        out.append(f"{path}: {json.dumps(a)[:200]}  !=  {json.dumps(b)[:200]}")
    elif isinstance(a, dict):
        for k in sorted(set(a) | set(b)):
            if k not in a:
                out.append(f"{path}/{k}: <missing>  !=  {json.dumps(b[k])[:200]}")
            elif k not in b:
                out.append(f"{path}/{k}: {json.dumps(a[k])[:200]}  !=  <missing>")
            else:
                walk(a[k], b[k], f"{path}/{k}", out)
    elif isinstance(a, list):
        if len(a) != len(b):
            out.append(f"{path}: len {len(a)} != {len(b)}")
        for i, (x, y) in enumerate(zip(a, b)):
            walk(x, y, f"{path}[{i}]", out)
    elif a != b:
        out.append(f"{path}: {json.dumps(a)[:200]}  !=  {json.dumps(b)[:200]}")


a = mask(json.load(open(sys.argv[1], encoding="utf-8")))
b = mask(json.load(open(sys.argv[2], encoding="utf-8")))
out = []
walk(a, b, "", out)
print("\n".join(out) if out else "IDENTICAL")
print(f"({len(out)} differences)")
sys.exit(1 if out else 0)
