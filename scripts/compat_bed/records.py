"""Single records of the system bucket as the drives hold them, put together from the inline data of their xl.meta files, so
that what one server wrote can be compared with what the other wrote for the same settings."""
import json
import os
import re

import disk

TIER_CONFIG = "config/tier-config.bin"
SITE_STATE = "config/site-replication/state.json"
HASH_BYTES = 32  # the bitrot hash in front of an inline shard
TIME = re.compile(r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(\.\d*[1-9])?Z")
ZERO_TIME = "0001-01-01T00:00:00Z"


def newest(data):
    """(object fields, inline data) of the newest version in the bytes of an xl.meta"""
    block, i = disk.unpack(data, 8)
    _, i = disk.unpack(data, i)  # checksum of the block
    inline = disk.unpack(data, i + 1)[0] if i < len(data) and data[i] == 1 else {}
    j = 0
    for _ in range(3):  # header version, meta version, number of versions
        _, j = disk.unpack(block, j)
    _, j = disk.unpack(block, j)  # header of the newest version
    body, _ = disk.unpack(block, j)
    return disk.unpack(body)[0]["V2Obj"], inline


def read(drives, relative):
    """{"data", "meta keys"} of one system record, None when no drive holds it"""
    shards, fields = {}, None
    for root in drives:
        path = os.path.join(root, disk.SYS, relative, "xl.meta")
        if not os.path.exists(path):
            continue
        with open(path, "rb") as f:
            fields, inline = newest(f.read())
        if not inline:
            return {"error": "the record is not inline"}
        shards[fields["EcIndex"]] = next(iter(inline.values()))[HASH_BYTES:]
    if fields is None:
        return None
    data = b"".join(shards[i] for i in range(1, fields["EcM"] + 1))[:fields["Size"]]
    keys = sorted(fields.get("MetaSys") or {}) + sorted(fields.get("MetaUsr") or {})
    return {"data": data, "meta keys": keys}


def sealed(record):
    return any("server-side-encryption" in k.lower() for k in record["meta keys"])


def comparable(record):
    """what has to be equal between two writers of the same settings: a sealed record differs in its bytes by its key"""
    if record is None or "error" in record:
        return record
    out = {"size": len(record["data"]), "meta keys": record["meta keys"], "sealed": sealed(record)}
    if not out["sealed"]:
        out["hex"] = record["data"].hex()
    return out


def outline(value, key=""):
    """the form of a JSON document: every name in the order written and the values that do not differ from run to run"""
    if isinstance(value, dict):
        if key == "peers":  # keyed by deployment id: the order of the ids and the form of each peer
            order = "ids sorted" if list(value) == sorted(value) else "ids not sorted"
            return [order] + sorted((outline(v) for v in value.values()), key=repr)
        return [[k, outline(v, k)] for k, v in value.items()]
    if isinstance(value, str):
        if key == "deploymentID":
            return "<id>"
        return "<time>" if TIME.fullmatch(value) and value != ZERO_TIME else value
    return value


def document(record):
    """the outline of a JSON record, with whether it is written compactly and without HTML characters unescaped"""
    if record is None or "error" in record:
        return record
    data = record["data"]
    try:
        value = json.loads(data)
    except ValueError:
        return {"not JSON, first bytes": data[:16].hex(), "meta keys": record["meta keys"]}
    compact = json.dumps(value, separators=(",", ":"), ensure_ascii=False).encode()
    return {"form": outline(value), "compact": len(compact) == len(data), "meta keys": record["meta keys"]}
