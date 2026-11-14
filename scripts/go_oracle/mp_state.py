"""Decode the persistent cluster state below the drives of a multi-pool data directory: mp_state.py <data-root> <out.json>
  pool.bin / rebalance.bin   (.minio.sys/<name>/xl.meta inline data: 2 byte format, 2 byte version, msgp), per drive that holds them
  .healing.bin               (.minio.sys/buckets/.healing.bin: msgp, per drive)
  format.json                (per drive: deployment id, this, sets)
  tree                       (sorted relative file list of every drive's .minio.sys without tmp/multipart noise)
Times are rendered as 'T:<sec>.<nsec>' so that two dumps can be compared structurally (compare_manifests.py)."""
import json
import os
import re
import struct
import sys

import msgpack

root, out = sys.argv[1], sys.argv[2]


def ext(code, data):
    if code == 5 and len(data) == 12:  # msgp time.Time: int64 unix seconds + int32 nanoseconds
        s, ns = struct.unpack(">qi", data)
        return "T:%d.%09d" % (s, ns)
    return {"ext": code, "hex": data.hex()}


def unpack(b):
    return msgpack.unpackb(b, raw=False, ext_hook=ext, strict_map_key=False)


def xlmeta_parse(path):
    """-> (object dict of the latest version (V2Obj), inline map versionID -> bytes)"""
    b = open(path, "rb").read()
    if b[:4] != b"XL2 ":
        raise ValueError("not xl.meta")
    assert b[8] == 0xC6
    n = struct.unpack(">I", b[9:13])[0]
    meta = b[13:13 + n]
    p = 13 + n
    assert b[p] == 0xCE
    rest = b[p + 5:]
    up = msgpack.Unpacker(raw=False, strict_map_key=False)
    up.feed(meta)
    _hv, _mv, nver = up.unpack(), up.unpack(), up.unpack()
    obj = None
    for _ in range(nver):
        up.unpack()  # header
        v = msgpack.unpackb(up.unpack(), raw=False, strict_map_key=False)
        if obj is None:
            obj = v.get("V2Obj")
    inl = {}
    if rest:
        assert rest[0] == 1, "inline data version %d" % rest[0]
        u2 = msgpack.Unpacker(raw=False, strict_map_key=False)
        u2.feed(rest[1:])
        inl = u2.unpack()
    return obj, inl


def read_config_object(paths):
    """Reassemble a small erasure coded inline object (2+2 ... data+parity) from the xl.meta of the drives of one set."""
    shards, size, dn, bsize = {}, None, None, None
    for pth in paths:
        if not os.path.exists(pth):
            continue
        obj, inl = xlmeta_parse(pth)
        if obj is None or not inl:
            continue
        size, dn, bsize = obj["Size"], obj["EcN"], obj["EcBSize"]
        shards[obj["EcIndex"]] = list(inl.values())[0]
    if size is None:
        return None
    out = b""
    for i in range(1, dn + 1):
        if i not in shards:
            raise ValueError("data shard %d missing on the examined drives" % i)
    # per block: hash(32) + shard bytes
    pos = {i: 0 for i in range(1, dn + 1)}
    remaining = size
    while remaining > 0:
        blk = min(bsize, remaining)
        sl = -(-blk // dn)
        chunk = b""
        for i in range(1, dn + 1):
            chunk += shards[i][pos[i] + 32:pos[i] + 32 + sl]
            pos[i] += 32 + sl
        out += chunk[:blk]
        remaining -= blk
    return out


def decode_state(paths):
    data = read_config_object(paths)
    if data is None:
        return {"error": "no inline data"}
    return {"format": struct.unpack("<H", data[0:2])[0], "version": struct.unpack("<H", data[2:4])[0], "body": unpack(data[4:])}


res = {"drives": {}, "pool.bin": {}, "rebalance.bin": {}, "healing": {}, "format": {}}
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
