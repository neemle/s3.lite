"""Count objects whose versions differ between two drives of one erasure set: mp_stale.py <data-root> <drive-a> <drive-b>
(e.g. /data p1/d2 p1/d3). Prints 'stale N of M' (objects missing or with other version ids / mod times / sizes on drive b)."""
import os
import sys

from mp_xl import objects_summary

root, a, b = sys.argv[1:4]
sa, sb = objects_summary(os.path.join(root, a)), objects_summary(os.path.join(root, b))


def ident(vs):
    return [(v.get("ID"), v.get("MTime"), v.get("Size"), v.get("Type")) for v in vs] if isinstance(vs, list) else vs


stale = [k for k in sa if k not in sb or ident(sa[k]) != ident(sb[k])]
print("stale %d of %d" % (len(stale), len(sa)))
for k in stale[:5]:
    print("  e.g. " + k)
