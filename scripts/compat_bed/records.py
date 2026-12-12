"""Single records of the system bucket as the drives hold them, put together from the inline data of their xl.meta
files, so that what one server wrote can be compared with what the other wrote for the same settings. A record that one
writer has and the other does not is a difference."""
import base64
import hashlib
import hmac
import json
import os
import re
import struct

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
    """{"data", "meta keys", "meta"} of one system record, None when no drive holds it"""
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
    return {"data": data, "meta keys": keys, "meta": {**(fields.get("MetaSys") or {}), **(fields.get("MetaUsr") or {})}}


def sealed(record):
    return any("server-side-encryption" in k.lower() for k in record["meta keys"])


def dare(key, data):
    """the plaintext of a DARE 2.0 stream (storage specification, part 3 section 3)"""
    from cryptography.hazmat.primitives.ciphers.aead import AESGCM, ChaCha20Poly1305
    out, at, number = b"", 0, 0
    while at < len(data):
        header = data[at:at + 16]
        end = at + 32 + struct.unpack("<H", header[2:4])[0] + 1
        if header[0] != 0x20 or end > len(data) or bool(header[4] & 0x80) != (end == len(data)):
            raise ValueError("not a DARE 2.0 stream at byte %d" % at)
        nonce = header[4:12] + bytes(a ^ b for a, b in zip(header[12:16], struct.pack("<I", number)))
        cipher = AESGCM(key) if header[1] == 0 else ChaCha20Poly1305(key)
        out += cipher.decrypt(nonce, data[at + 16:end], header[:4])
        at, number = end, number + 1
    return out


def unseal(record, relative, kms_key):
    """the plaintext of a server-side encrypted (SSE-S3) system record under the built-in KMS key "name:base64" (storage
    specification, part 3 nodes A and B)"""
    from cryptography.hazmat.primitives.ciphers.aead import AESGCM
    mark = "server-side-encryption-"
    meta = {k.lower().split(mark)[1]: v for k, v in record["meta"].items() if mark in k.lower()}
    path = "%s/%s" % (disk.SYS, relative)

    def mac(key, message):
        return hmac.new(key, message, hashlib.sha256).digest()

    data_key = base64.b64decode(meta["s3-kms-sealed-key"])  # ciphertext, IV (16), nonce (12)
    context = json.dumps({disk.SYS: path}, separators=(",", ":")).encode()
    sealing = mac(base64.b64decode(kms_key.split(":", 1)[1]), data_key[-28:-12])
    external = AESGCM(sealing).decrypt(data_key[-12:], data_key[:-28], context)
    bound = base64.b64decode(meta["iv"]) + b"SSE-S3" + meta["seal-algorithm"] + path.encode()
    return dare(dare(mac(external, bound), base64.b64decode(meta["s3-sealed-key"])), record["data"])


def comparable(record, relative="", kms_key=None):
    """what has to be equal between two writers of the same settings: a sealed record differs in its bytes by its keys,
    so it is its plaintext that is compared"""
    if record is None or "error" in record:
        return record
    out = {"size": len(record["data"]), "meta keys": record["meta keys"], "sealed": sealed(record)}
    if not out["sealed"]:
        out["hex"] = record["data"].hex()
    elif kms_key:
        out["hex"] = unseal(record, relative, kms_key).hex()
    return out


def outline(value, key="", ids=None):
    """the form of a JSON document: every name in the order written and the values that do not differ from run to run.
    `ids` gives each deployment id of the run a name that does not, for the peer keys and the ids inside the peers"""
    ids = ids or {}
    if isinstance(value, dict):
        if key == "peers":  # keyed by deployment id: the order of the ids and the form of each peer
            order = "ids sorted" if list(value) == sorted(value) else "ids not sorted"
            return [order] + sorted(([ids.get(k, k), outline(v, "", ids)] for k, v in value.items()), key=repr)
        return [[k, outline(v, k, ids)] for k, v in value.items()]
    if isinstance(value, str):
        if key == "deploymentID":
            return ids.get(value, value)
        return "<time>" if TIME.fullmatch(value) and value != ZERO_TIME else value
    return value


def document(record, ids=None):
    """the outline of a JSON record, with whether it is written compactly and without HTML characters unescaped"""
    if record is None or "error" in record:
        return record
    data = record["data"]
    try:
        value = json.loads(data)
    except ValueError:
        return {"not JSON, first bytes": data[:16].hex(), "meta keys": record["meta keys"]}
    compact = json.dumps(value, separators=(",", ":"), ensure_ascii=False).encode()
    return {"form": outline(value, ids=ids), "compact": len(compact) == len(data), "meta keys": record["meta keys"]}


def compare_writers(layout, keys, written):
    """1 when one of `keys` is missing for a writer or the two writers differ in it; written[writer][key]"""
    failed = 0
    for key in keys:
        a, b = (written.get(writer, {}).get(key) for writer in ("original", "ours"))
        if a is None or b is None or "error" in a or "error" in b or a != b:
            found = (layout, key, a, b)
            print("%s: FAILED: %s is missing or differs between the writers: original %s, ours %s" % found)
            failed = 1
    return failed
