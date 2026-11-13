"""Turn selected objects of a 4-drive Go export into the legacy xl.json layout (pre-2020 MinIO volumes).

For every drive: <bucket>/<object>/<datadir>/part.N + xl.meta  ->  <bucket>/<object>/part.N + xl.json
The part files are reused untouched (same streaming HighwayHash256S bitrot framing and shard bytes), only the metadata
moves from msgp xl.meta to the JSON xl.json written by old releases. Usage: make_legacy.py <data-root> <manifest.json>
"""
import hashlib
import json
import os
import shutil
import sys
import zlib

root, manifest = sys.argv[1], sys.argv[2]
mf = json.load(open(manifest, encoding="utf-8"))
vers = {v["Key"]: v for v in mf["buckets"]["plain"]["versions"]}
DRIVES = 4
TARGETS = ["large-300k", "mp-3parts"]  # objects whose shards are not inline in xl.meta


def hash_order(key, n):
    start = (zlib.crc32(key.encode()) & 0xFFFFFFFF) % n
    return [1 + ((start + i) % n) for i in range(1, n + 1)]


for key in TARGETS:
    v = vers[key]
    size = v["Size"]
    etag = v["ETag"].strip('"')
    dist = hash_order("plain/" + key, DRIVES)  # Go: newFileInfo(pathJoin(bucket, object)) -> hashOrder(bucket/object)
    parts_n = 3 if key == "mp-3parts" else 1
    sizes = [5 * 1024 * 1024, 5 * 1024 * 1024, 1000] if parts_n == 3 else [size]
    for d in range(DRIVES):
        odir = os.path.join(root, "d%d" % (d + 1), "plain", key)
        sub = [e for e in os.listdir(odir) if os.path.isdir(os.path.join(odir, e))]
        assert len(sub) == 1, (odir, sub)
        dd = os.path.join(odir, sub[0])
        for e in os.listdir(dd):
            shutil.move(os.path.join(dd, e), os.path.join(odir, e))
        os.rmdir(dd)
        os.remove(os.path.join(odir, "xl.meta"))
        meta = {"content-type": v["head"].get("ContentType", "binary/octet-stream"), "etag": etag}
        for mk, mv in v["head"].get("Metadata", {}).items():
            meta["X-Amz-Meta-" + mk.capitalize()] = mv
        xl = {
            "version": "1.0.1", "format": "xl",
            "stat": {"size": size, "modTime": v["LastModified"].replace("+00:00", "Z")},
            "erasure": {"algorithm": "klauspost/reedsolomon/vandermonde", "data": 2, "parity": 2, "blockSize": 1048576,
                        "index": dist[d], "distribution": dist,
                        "checksum": [{"name": "part.%d" % (i + 1), "algorithm": "highwayhash256S", "hash": ""} for i in range(parts_n)]},
            "minio": {"release": "RELEASE.2019-12-17T23-16-33Z"},
            "meta": meta,
            "parts": [{"number": i + 1, "name": "part.%d" % (i + 1), "etag": "", "size": sizes[i], "actualSize": sizes[i]} for i in range(parts_n)],
        }
        json.dump(xl, open(os.path.join(odir, "xl.json"), "w"), separators=(",", ":"))
    print("legacy:", key, "distribution", dist)

# format.json -> the CRCMOD distribution algorithm of releases before 2020-06: current releases read xl.json only while a drive's
# format has this algorithm (xlStorage.formatLegacy). (Format V1/V2 volumes are migrated to V3 on start; not generated here:
# the V2 -> V3 migration drops the deployment id, which a real old volume gets assigned again by the first start.)
for d in range(DRIVES):
    p = os.path.join(root, "d%d" % (d + 1), ".minio.sys", "format.json")
    f = json.load(open(p))
    f["xl"]["distributionAlgo"] = "CRCMOD"
    json.dump(f, open(p, "w"), separators=(",", ":"))
print("format.json rewritten with distributionAlgo CRCMOD")
