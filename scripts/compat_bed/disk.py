"""The drives themselves: file digests (what a turn changed), planted records, and the structure of what was written
, so that the bytes of two writers can be compared without their random ids and times."""
import hashlib
import json
import os
import re
import struct

SYS = ".minio.sys"
VOLATILE = re.compile(r"/(tmp|\.trash)/|\.usage|\.tracker|\.bloomcycle|background-ops|\.heal|data-usage|scanner|\.metacache|ilm-stats|"
                      r"replication/|" + re.escape(SYS) + r"/buckets/\.")
PLANTED = [SYS + "/config/bed-feature/state.json", SYS + "/buckets/plain/bed-feature.bin", SYS + "/bed-feature/records.msgp"]


def files(drives):
    """{"d1/relative/path": sha256}"""
    out = {}
    for i, root in enumerate(drives, 1):
        for d, _, names in os.walk(root):
            for n in names:
                p = os.path.join(d, n)
                try:
                    out["d%d/%s" % (i, os.path.relpath(p, root))] = hashlib.sha256(open(p, "rb").read()).hexdigest()[:16]
                except OSError:
                    pass
    return out


def changes(before, after):
    """what a turn did to files that carry data or settings (volatile bookkeeping left out)"""
    out = {}
    for p in sorted(set(before) | set(after)):
        if VOLATILE.search("/" + p):
            continue
        a, b = before.get(p), after.get(p)
        if a != b:
            out[generic(p)] = "added" if a is None else "removed" if b is None else "rewritten"
    return out


def plant(drives):
    for i, root in enumerate(drives, 1):
        for rel in PLANTED:
            p = os.path.join(root, rel)
            os.makedirs(os.path.dirname(p), exist_ok=True)
            open(p, "wb").write(b'{"feature":"unknown to both","drive":%d}' % i)


def planted_damage(drives):
    bad = []
    for i, root in enumerate(drives, 1):
        for rel in PLANTED:
            p = os.path.join(root, rel)
            if not os.path.exists(p) or open(p, "rb").read() != b'{"feature":"unknown to both","drive":%d}' % i:
                bad.append("d%d/%s" % (i, rel))
    return bad


def generic(p):
    p = re.sub(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}(x\d+)?", "<uuid>", p)
    p = re.sub(r"(?<=/)[0-9a-f]{64}(?=/|$)", "<hex>", p)
    p = re.sub(r"(?<=/)[A-Za-z0-9_-]{40,}(?=/|$)", "<id>", p)
    return p


def unpack(b, i=0):
    """a MessagePack value at b[i]; returns (value, next index). Maps keep their order as a list of pairs in a dict."""
    c = b[i]
    i += 1
    if c <= 0x7f:
        return c, i
    if c >= 0xe0:
        return c - 0x100, i
    if 0x80 <= c <= 0x8f:
        return unpack_map(b, i, c & 0x0f)
    if 0x90 <= c <= 0x9f:
        return unpack_list(b, i, c & 0x0f)
    if 0xa0 <= c <= 0xbf:
        n = c & 0x1f
        return b[i:i + n].decode("utf-8", "surrogateescape"), i + n
    if c == 0xc0:
        return None, i
    if c in (0xc2, 0xc3):
        return c == 0xc3, i
    sizes = {0xc4: 1, 0xc5: 2, 0xc6: 4, 0xd9: 1, 0xda: 2, 0xdb: 4, 0xc7: 1, 0xc8: 2, 0xc9: 4}
    if c in sizes:
        w = sizes[c]
        n = int.from_bytes(b[i:i + w], "big")
        i += w
        if c in (0xc7, 0xc8, 0xc9):
            return ("ext", b[i], b[i + 1:i + 1 + n]), i + 1 + n
        v = b[i:i + n]
        return (v.decode("utf-8", "surrogateescape") if c >= 0xd9 else bytes(v)), i + n
    nums = {0xca: ">f", 0xcb: ">d", 0xcc: ">B", 0xcd: ">H", 0xce: ">I", 0xcf: ">Q", 0xd0: ">b", 0xd1: ">h", 0xd2: ">i", 0xd3: ">q"}
    if c in nums:
        n = struct.calcsize(nums[c])
        return struct.unpack(nums[c], b[i:i + n])[0], i + n
    if 0xd4 <= c <= 0xd8:
        n = 1 << (c - 0xd4)
        return ("ext", b[i], b[i + 1:i + 1 + n]), i + 1 + n
    if c in (0xdc, 0xdd):
        w = 2 if c == 0xdc else 4
        return unpack_list(b, i + w, int.from_bytes(b[i:i + w], "big"))
    if c in (0xde, 0xdf):
        w = 2 if c == 0xde else 4
        return unpack_map(b, i + w, int.from_bytes(b[i:i + w], "big"))
    raise ValueError("MessagePack byte %02x" % c)


def unpack_map(b, i, n):
    out = {}
    for _ in range(n):
        k, i = unpack(b, i)
        out[k], i = unpack(b, i)
    return out, i


def unpack_list(b, i, n):
    out = []
    for _ in range(n):
        v, i = unpack(b, i)
        out.append(v)
    return out, i


def xl_meta(data):
    """(structure, inline map) of an xl.meta file"""
    if data[:4] != b"XL2 ":
        return {"magic": data[:4].hex()}, {}
    major, minor = struct.unpack("<HH", data[4:8])
    block, i = unpack(data, 8)
    crc_marker = data[i]
    _, i = unpack(data, i)
    inline = {}
    if i < len(data) and data[i] == 1:
        inline, _ = unpack(data, i + 1)
    out = {"format": "%d.%d" % (major, minor), "checksum marker": "%02x" % crc_marker, "block marker": "%02x" % data[8]}
    j = 0
    out["header version"], j = unpack(block, j)
    out["meta version"], j = unpack(block, j)
    count, j = unpack(block, j)
    versions = []
    for _ in range(count):
        hdr, j = unpack(block, j)
        body, j = unpack(block, j)
        h, _ = unpack(hdr)
        o, _ = unpack(body)
        v = {"header fields": len(h), "type": h[3], "flags": h[4], "parity": h[5], "data": h[6], "body keys": list(o),
             "writer version set": bool(o.get("v"))}
        for rec in ("V2Obj", "DelObj"):
            if rec in o:
                r = o[rec]
                v[rec + " keys"] = list(r)
                v["MetaSys"] = sorted(r.get("MetaSys") or {})
                v["MetaUsr"] = sorted(r.get("MetaUsr") or {})
                v["null maps"] = [k for k in ("MetaSys", "MetaUsr", "PartETags", "PartASizes") if k in r and r[k] is None]
        versions.append(v)
    out["versions"] = versions
    out["inline"] = bool(inline)
    return out, inline


def shape(x):
    """names and kinds, not values"""
    if isinstance(x, dict):
        return {str(k): shape(v) for k, v in x.items()}
    if isinstance(x, list):
        return [shape(x[0])] if x else []
    if isinstance(x, (bytes, str)):
        return "bytes" if isinstance(x, bytes) else "str"
    if isinstance(x, bool):
        return "bool"
    if isinstance(x, (int, float)):
        return "number"
    return "ext" if isinstance(x, tuple) else "null"


def content_shape(data):
    if data[:1] in (b"{", b"["):
        try:
            return {"json": shape(json.loads(data)), "key order": list(json.loads(data))}
        except ValueError:
            pass
    if len(data) > 5 and data[:4] in (b"\x01\x00\x01\x00", b"\x01\x00\x02\x00", b"\x01\x00\x03\x00"):
        try:
            v, end = unpack(data, 4)
            return {"header": data[:4].hex(), "msgpack": shape(v), "key order": list(v) if isinstance(v, dict) else [],
                    "trailing bytes": len(data) - end}
        except (ValueError, IndexError):
            pass
    return {"opaque": "len>0" if data else "empty", "first byte": data[:1].hex() if len(data) < 8 else "-"}


def structure(drive):
    """{generic path: structure} of one drive"""
    found = {}
    for d, _, names in os.walk(drive):
        for n in sorted(names):
            p = os.path.join(d, n)
            rel = os.path.relpath(p, drive)
            if VOLATILE.search("/" + rel) or "bed-feature" in rel:
                continue
            data = open(p, "rb").read()
            key = structure_key(rel)
            if n == "xl.meta":
                try:
                    s, inline = xl_meta(data)
                    if rel.startswith(SYS + "/") and not rel.startswith(SYS + "/multipart") and inline:
                        # a system record on one drive: 32 bytes of bitrot hash, then the record itself
                        s["record"] = content_shape(next(iter(inline.values()))[32:])
                except (ValueError, IndexError, KeyError, TypeError, struct.error) as e:
                    s = {"unreadable": repr(e)}
            elif n == "format.json":
                s = {"json": shape(json.loads(data)), "key order": list(json.loads(data)), "newline": data.endswith(b"\n")}
            elif n.endswith(".meta"):
                s = content_shape(data)
            else:
                s = {"file": "data"}
            found.setdefault(key, []).append(s)
    return collapse(found)


def structure_key(rel):
    """the generic path of a file for its structure: the directory of a pending upload is a digest of bucket and object, the
    same for both writers, so it stays; the access key of a temporary credential is random"""
    rel = rel.replace(os.sep, "/")
    digest = re.match(re.escape(SYS) + r"/multipart/([0-9a-f]{64})/(.*)", rel)
    if digest:
        return "%s/multipart/%s/%s" % (SYS, digest[1], generic(digest[2]))
    return generic(re.sub("^(%s/config/iam/sts/)[^/]+/" % re.escape(SYS), r"\1<key>/", rel))


def collapse(found):
    """one entry for each shape of a generic path, in an order that does not depend on the names the shapes came from"""
    out = {}
    for key, shapes in found.items():
        for s in sorted({json.dumps(s, sort_keys=True, default=str): s for s in shapes}.items()):
            out[key] = s[1]
            key += "+"
    return out
