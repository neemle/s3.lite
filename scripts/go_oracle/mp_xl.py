"""xl.meta / config object decoding helpers shared by mp_state.py and mp_stale.py (DOS-83 multi-pool suite)."""
import os
import struct

import msgpack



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


def xlmeta_versions(path):
    """Every version of an xl.meta as a comparable summary (random ids / data dirs / shard bytes left out)."""
    b = open(path, "rb").read()
    n = struct.unpack(">I", b[9:13])[0]
    up = msgpack.Unpacker(raw=False, strict_map_key=False)
    up.feed(b[13:13 + n])
    _hv, _mv, nver = up.unpack(), up.unpack(), up.unpack()
    out = []
    for _ in range(nver):
        hdr = up.unpack()
        v = msgpack.unpackb(up.unpack(), raw=False, strict_map_key=False)
        o = v.get("V2Obj") or v.get("DelObj") or {}
        keep = {k: (x.hex() if isinstance(x, bytes) else x) for k, x in o.items() if k not in ("DDir", "MTime")}
        if not os.environ.get("MP_STATE_NOMTIME"):
            keep["MTime"] = o.get("MTime")
        keep["Type"] = v.get("Type")
        keep["hdr_flags"] = hdr[-1] if isinstance(hdr, list) else None
        out.append(keep)
    return out


def objects_summary(base):
    """relative object dir -> versions summary, for every xl.meta below a drive (bucket data, not .minio.sys)."""
    res = {}
    for dp, dn, fn in os.walk(base):
        rel = os.path.relpath(dp, base)
        if rel == "." or rel.split(os.sep)[0] == ".minio.sys":
            continue
        if "xl.meta" in fn:
            try:
                res[rel.replace(os.sep, "/")] = xlmeta_versions(os.path.join(dp, "xl.meta"))
            except Exception as e:  # noqa
                res[rel.replace(os.sep, "/")] = {"error": repr(e)}
    return res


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
