"""Decode the persistent cluster state below the drives of a multi-pool data directory: mp_state.py <data-root> <out.json>
  pool.bin / rebalance.bin   (.minio.sys/<name>/xl.meta inline data: 2 byte format, 2 byte version, msgp), per drive that holds them
  .healing.bin               (.minio.sys/buckets/.healing.bin: msgp, per drive)
  format.json                (per drive: deployment id, this, sets)
  tree                       (sorted relative file list of every drive's .minio.sys without tmp/multipart noise)
Times are rendered as 'T:<sec>.<nsec>' so that two dumps can be compared structurally (compare_manifests.py)."""
import json
import os
import re
import sys

from mp_xl import decode_state, objects_summary, unpack

root, out = sys.argv[1], sys.argv[2]

res = {"drives": {}, "pool.bin": {}, "rebalance.bin": {}, "healing": {}, "format": {}, "objects": {}}
for pool in sorted(os.listdir(root)):
    pdir = os.path.join(root, pool)
    if not os.path.isdir(pdir) or pool.startswith("."):
        continue
    for d in sorted(os.listdir(pdir)):
        base = os.path.join(pdir, d)
        sysd = os.path.join(base, ".minio.sys")
        if not os.path.isdir(sysd):
            continue
        key = pool + "/" + d
        if os.environ.get("MP_STATE_META"):
            res["objects"][key] = objects_summary(base)
        tree = []
        for dp, dn, fn in os.walk(sysd):
            rel = os.path.relpath(dp, sysd)
            if rel.startswith("tmp") or rel.startswith("multipart") or rel.startswith("buckets/.usage") :
                continue
            for f in fn:
                tree.append(os.path.normpath(os.path.join(rel, f)).replace(os.sep, "/"))
        uu = re.compile(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}")
        res["drives"][key] = {t: 1 for t in sorted({uu.sub("<uuid>", t) for t in tree}) if "/.metacache/" not in t and not t.endswith(".bkp")}
        for name in ("pool.bin", "rebalance.bin"):
            p = os.path.join(sysd, name, "xl.meta")
            if os.path.exists(p) and pool not in res[name]:
                # one set per pool in this suite: the four drives of the pool hold the shards
                sib = [os.path.join(pdir, x, ".minio.sys", name, "xl.meta") for x in sorted(os.listdir(pdir))]
                try:
                    res[name][pool] = decode_state(sib)
                except Exception as e:  # noqa
                    res[name][pool] = {"error": repr(e)}
        hp = os.path.join(sysd, "buckets", ".healing.bin")
        if os.path.exists(hp):
            try:
                res["healing"][key] = unpack(open(hp, "rb").read())
            except Exception as e:  # noqa
                res["healing"][key] = {"error": repr(e)}
        fp = os.path.join(sysd, "format.json")
        if os.path.exists(fp):
            f = json.load(open(fp))
            res["format"][key] = {"id": f.get("id"), "this": f["xl"]["this"], "sets": f["xl"]["sets"], "dist": f["xl"].get("distributionAlgo")}
json.dump(res, open(out, "w"), indent=1, sort_keys=True, ensure_ascii=False, default=str)
print("state written", out, {k: len(v) for k, v in res.items()})
