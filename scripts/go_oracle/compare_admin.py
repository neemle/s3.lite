"""Diff two oracle-admin dump outputs (leading non-JSON lines are ignored). Usage: compare_admin.py a b"""
import json
import sys


def load(p):
    t = open(p, encoding="utf-8").read()
    return json.loads(t[t.index("{"):])


def d(x, y, p=""):
    if isinstance(x, dict) and isinstance(y, dict):
        for k in sorted(set(x) | set(y)):
            if k not in x:
                print("ONLY-B", p + "/" + k, str(y[k])[:140])
            elif k not in y:
                print("ONLY-A", p + "/" + k, str(x[k])[:140])
            else:
                d(x[k], y[k], p + "/" + k)
    elif isinstance(x, list) and isinstance(y, list) and sorted(map(str, x)) == sorted(map(str, y)):
        return
    elif x != y:
        print("DIFF", p, str(x)[:140], "|", str(y)[:140])


d(load(sys.argv[1]), load(sys.argv[2]))
