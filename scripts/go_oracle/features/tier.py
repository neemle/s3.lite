"""Tiering scenario (DOS-83), run inside the s3lite-oracle-py container.
  tier.py gen   <endpoint>                     buckets/objects + lifecycle Transition rule, waits until the scanner transitioned them
  tier.py check <endpoint> <tier-ep> <out.json> [--mutate]   reads everything back, restore / delete / new object / free-version cleanup
"""
import hashlib
import json
import sys
import time

from botocore.exceptions import ClientError
from common import client, pattern, pattern_mp

AK, SK = "featroot", "featrootsecret"


def cl(ep):
    return client(ep, AK, SK)


def wait_for(fn, timeout, step=1.0):
    end = time.time() + timeout
    while time.time() < end:
        try:
            r = fn()
            if r:
                return r
        except Exception:
            pass
        time.sleep(step)
    return None


def put_mp(c, b, k, sizes, **kw):
    u = c.create_multipart_upload(Bucket=b, Key=k, **kw)["UploadId"]
    parts = []
    for i, n in enumerate(sizes, 1):
        e = c.upload_part(Bucket=b, Key=k, UploadId=u, PartNumber=i, Body=pattern_mp(n, i))["ETag"]
        parts.append({"PartNumber": i, "ETag": e})
    c.complete_multipart_upload(Bucket=b, Key=k, UploadId=u, MultipartUpload={"Parts": parts})


RULE_TB = {"Rules": [{"ID": "tr", "Status": "Enabled", "Filter": {"Prefix": "tier/"},
                       "Transitions": [{"Days": 0, "StorageClass": "WARM"}],
                       "NoncurrentVersionTransitions": [{"NoncurrentDays": 0, "StorageClass": "WARM"}]}]}
RULE_TU = {"Rules": [{"ID": "tr", "Status": "Enabled", "Filter": {"Prefix": "tier/"}, "Transitions": [{"Days": 0, "StorageClass": "WARM"}]}]}


def gen(c):
    c.create_bucket(Bucket="tbv")
    c.put_bucket_versioning(Bucket="tbv", VersioningConfiguration={"Status": "Enabled"})
    c.create_bucket(Bucket="tbu")
    c.put_object(Bucket="tbv", Key="tier/small", Body=pattern(1024, 1), ContentType="text/plain")
    c.put_object(Bucket="tbv", Key="tier/big", Body=pattern(300 * 1024, 2))
    put_mp(c, "tbv", "tier/mp", [5 * 1024 * 1024, 1024])
    c.put_object(Bucket="tbv", Key="tier/ver", Body=pattern(2000, 3))
    c.put_object(Bucket="tbv", Key="tier/ver", Body=pattern(3000, 4))
    c.put_object(Bucket="tbv", Key="tier/meta", Body=pattern(5000, 5), Metadata={"color": "blue", "n": "1"}, ContentType="application/x-feat",
                 Tagging="k1=v1&k2=v2", CacheControl="max-age=5")
    c.put_object(Bucket="tbv", Key="tier/sse", Body=pattern(200 * 1024, 6), ServerSideEncryption="AES256")
    c.put_object(Bucket="tbv", Key="tier/del", Body=pattern(4096, 7))
    c.put_object(Bucket="tbv", Key="keep/obj", Body=pattern(4096, 8))
    c.put_object(Bucket="tbu", Key="tier/u1", Body=pattern(100 * 1024, 9))
    c.put_object(Bucket="tbu", Key="keep/u2", Body=pattern(10, 9))
    c.put_bucket_lifecycle_configuration(Bucket="tbv", LifecycleConfiguration=RULE_TB)
    c.put_bucket_lifecycle_configuration(Bucket="tbu", LifecycleConfiguration=RULE_TU)
    ok = wait_for(lambda: all_transitioned(c), 240, 2)
    print("transitioned:", bool(ok))
    sys.exit(0 if ok else 1)


def versions(c, b):
    out = []
    for p in c.get_paginator("list_object_versions").paginate(Bucket=b):
        out += [("v", v) for v in p.get("Versions", [])] + [("d", d) for d in p.get("DeleteMarkers", [])]
    return out


def all_transitioned(c):
    for b in ("tbv", "tbu"):
        for kind, v in versions(c, b):
            if kind == "v" and v["Key"].startswith("tier/") and v.get("StorageClass", "STANDARD") != "WARM":
                return False
    return True


HDRS = ["Content-Length", "Content-Type", "ETag", "x-amz-storage-class", "x-amz-restore", "x-amz-version-id", "x-amz-delete-marker",
        "x-amz-server-side-encryption", "x-amz-tagging-count", "Cache-Control", "x-amz-expiration", "x-amz-meta-color", "x-amz-meta-n",
        "x-amz-replication-status", "x-amz-mp-parts-count", "Accept-Ranges", "x-amz-transition-tier"]


def rec(c, b, k, vid=None):
    kw = {"Bucket": b, "Key": k}
    if vid:
        kw["VersionId"] = vid
    r = {}
    try:
        h = c.head_object(**kw)["ResponseMetadata"]["HTTPHeaders"]
        r["head"] = {x.lower(): h[x.lower()] for x in HDRS if x.lower() in h and x.lower() != "x-amz-version-id"}
    except ClientError as e:
        r["head"] = "ERR " + e.response["Error"]["Code"]
    try:
        o = c.get_object(**kw)
        body = o["Body"].read()
        r["get"] = {"len": len(body), "sha": hashlib.sha256(body).hexdigest()[:16], "storage": o.get("StorageClass"), "restore": o.get("Restore")}
    except ClientError as e:
        r["get"] = "ERR " + e.response["Error"]["Code"] + " " + str(e.response["ResponseMetadata"]["HTTPStatusCode"])
    try:
        o = c.get_object(Range="bytes=10-99", **kw)
        r["range"] = hashlib.sha256(o["Body"].read()).hexdigest()[:16]
    except ClientError as e:
        r["range"] = "ERR " + e.response["Error"]["Code"]
    try:
        r["tags"] = {t["Key"]: t["Value"] for t in c.get_object_tagging(**kw)["TagSet"]}
    except ClientError as e:
        r["tags"] = "ERR " + e.response["Error"]["Code"]
    return r


def snapshot(c):
    s = {}
    for b in ("tbv", "tbu"):
        d = {}
        vs = versions(c, b)
        for kind, v in sorted(vs, key=lambda kv: (kv[1]["Key"], kv[1].get("Size", -1), kv[1].get("ETag", ""))):
            name = f"{v['Key']}#{v.get('Size', 'dm')}"
            e = {"kind": kind, "latest": v["IsLatest"], "storage": v.get("StorageClass"), "size": v.get("Size"), "etag": v.get("ETag")}
            if kind == "v":
                e.update(rec(c, b, v["Key"], v["VersionId"] if b == "tbv" else None))
            d[name] = e
        d["_list_v2"] = [(o["Key"], o["Size"], o.get("StorageClass")) for o in c.list_objects_v2(Bucket=b).get("Contents", [])]
        s[b] = d
    return s


def tier_objects(tc):
    n, size = 0, 0
    for p in tc.get_paginator("list_objects_v2").paginate(Bucket="tierb"):
        for o in p.get("Contents", []):
            n += 1
            size += o["Size"]
    return {"count": n, "bytes": size}


def restored(c, k):
    return 'ongoing-request="false"' in (c.head_object(Bucket="tbv", Key=k).get("Restore") or "")


def check(c, tc, out, mutate):
    res = {"start": snapshot(c), "tier_start": tier_objects(tc)}
    r = c.restore_object(Bucket="tbv", Key="tier/big", RestoreRequest={"Days": 1})
    res["restore_status"] = r["ResponseMetadata"]["HTTPStatusCode"]
    res["restore_done"] = bool(wait_for(lambda: restored(c, "tier/big"), 90))
    res["after_restore"] = rec(c, "tbv", "tier/big")
    try:
        r2 = c.restore_object(Bucket="tbv", Key="tier/big", RestoreRequest={"Days": 2})
        res["restore_again_status"] = r2["ResponseMetadata"]["HTTPStatusCode"]
    except ClientError as e:
        res["restore_again_status"] = "ERR " + e.response["Error"]["Code"]
    try:
        c.restore_object(Bucket="tbv", Key="keep/obj", RestoreRequest={"Days": 1})
        res["restore_nontransitioned"] = "ok"
    except ClientError as e:
        res["restore_nontransitioned"] = "ERR " + e.response["Error"]["Code"]
    for k in ("tier/mp", "tier/sse"):
        c.restore_object(Bucket="tbv", Key=k, RestoreRequest={"Days": 1})
        wait_for(lambda k=k: restored(c, k), 90)
        res["after_restore_" + k] = rec(c, "tbv", k)
    c.delete_object(Bucket="tbv", Key="tier/small")
    res["small_after_dm"] = {"get": rec(c, "tbv", "tier/small")["get"]}
    before = tier_objects(tc)["count"]
    dv = [v["VersionId"] for kind, v in versions(c, "tbv") if kind == "v" and v["Key"] == "tier/del"]
    if dv:
        c.delete_object(Bucket="tbv", Key="tier/del", VersionId=dv[0])
        res["tier_count_before_delete"] = before
        res["tier_count_after_delete"] = wait_for(lambda: tier_objects(tc)["count"] if tier_objects(tc)["count"] < before else None, 120, 2)
    c.delete_object(Bucket="tbu", Key="tier/u1")
    res["tu_after_delete"] = rec(c, "tbu", "tier/u1")["get"]
    if mutate:
        c.put_object(Bucket="tbv", Key="tier/new1", Body=pattern(50 * 1024, 11))
        put_mp(c, "tbv", "tier/new2", [5 * 1024 * 1024, 2048])
        res["new_transitioned"] = bool(wait_for(lambda: all_transitioned(c), 240, 2))
        res["new1"] = rec(c, "tbv", "tier/new1")
        res["new2"] = rec(c, "tbv", "tier/new2")
    res["tier_end"] = tier_objects(tc)
    res["end"] = snapshot(c)
    json.dump(res, open(out, "w"), indent=1, sort_keys=True)
    print("check done ->", out)


if __name__ == "__main__":
    mode = sys.argv[1]
    c = cl(sys.argv[2])
    if mode == "gen":
        gen(c)
    else:
        check(c, cl(sys.argv[3]), sys.argv[4], "--mutate" in sys.argv)
