"""Everything a client can see of the data on a server, as a JSON-able dictionary keyed by name (not by position)."""
import hashlib
import json

import requests

import s3util

HEAD_FIELDS = ("ContentLength", "ETag", "ContentType", "ContentEncoding", "ContentDisposition", "ContentLanguage", "CacheControl",
               "ExpiresString", "Metadata", "VersionId", "LastModified", "StorageClass", "ServerSideEncryption", "SSEKMSKeyId",
               "SSECustomerAlgorithm", "SSECustomerKeyMD5", "PartsCount", "ObjectLockMode", "ObjectLockRetainUntilDate",
               "ObjectLockLegalHoldStatus", "ChecksumCRC32", "ChecksumCRC32C", "ChecksumSHA1", "ChecksumSHA256", "ChecksumCRC64NVME",
               "ChecksumType", "Expiration", "ReplicationStatus", "DeleteMarker", "Restore")


def plain(o):
    if isinstance(o, dict):
        return {k: plain(v) for k, v in o.items() if k not in ("ResponseMetadata", "Body")}
    if isinstance(o, (list, tuple)):
        return [plain(x) for x in o]
    if hasattr(o, "isoformat"):
        return o.isoformat()
    if isinstance(o, bytes):
        return o.hex()
    return o


def call(fn, **kw):
    try:
        return fn(**kw)
    except Exception as e:  # noqa: BLE001
        return {"error": s3util.error_of(e)}


def body(c, kw, size):
    r = call(c.get_object, **kw)
    if "error" in r:
        return r
    try:
        data = r["Body"].read()
    except Exception as e:  # noqa: BLE001
        return {"error": "read: " + s3util.error_of(e)}
    out = {"len": len(data), "sha256": hashlib.sha256(data).hexdigest()[:24]}
    ranges = []
    if size > 20:
        ranges = ["bytes=5-15", "bytes=-7"]
    if size > 200000:
        ranges += ["bytes=65530-65545", "bytes=%d-%d" % (size - 100000, size - 99900)]
    if size > 9 * s3util.MIB:
        ranges += ["bytes=%d-%d" % (5 * s3util.MIB - 5, 5 * s3util.MIB + 5), "bytes=%d-%d" % (9 * s3util.MIB - 3, 9 * s3util.MIB + 3)]
    for rng in ranges:
        rr = call(c.get_object, Range=rng, **kw)
        try:
            got = rr["Body"].read() if "Body" in rr else None
        except Exception as e:  # noqa: BLE001
            got, rr = None, {"error": "read: " + s3util.error_of(e)}
        if got is None:
            out[rng] = rr
            continue
        # a range must equal the same slice of the full body
        a, b = rng[6:].split("-")
        want = data[-int(b):] if a == "" else data[int(a):int(b) + 1]
        out[rng] = "ok" if got == want else "WRONG BYTES"
    return out


def all_versions(c, bucket):
    out, km, vm = [], None, None
    for _ in range(500):
        kw = {"Bucket": bucket, "MaxKeys": 7}
        if km is not None:
            kw["KeyMarker"] = km
            if vm:
                kw["VersionIdMarker"] = vm
        r = call(c.list_object_versions, **kw)
        if "error" in r:
            return out, r
        out += [(False, x) for x in r.get("Versions", [])] + [(True, x) for x in r.get("DeleteMarkers", [])]
        if not r.get("IsTruncated"):
            return out, None
        km, vm = r.get("NextKeyMarker"), r.get("NextVersionIdMarker")
    return out, {"error": "the version listing does not end"}


def one_version(c, bucket, marker, x, lock):
    key, vid = x["Key"], x["VersionId"]
    kw = {"Bucket": bucket, "Key": key, "VersionId": vid}
    e = {"latest": x["IsLatest"], "marker": marker, "listed": plain({k: x.get(k) for k in ("ETag", "Size", "LastModified", "StorageClass")})}
    if marker:
        return e
    extra = s3util.ssec_of(key)
    hd = call(c.head_object, ChecksumMode="ENABLED", **kw, **extra)
    e["head"] = hd if "error" in hd else plain({k: hd[k] for k in HEAD_FIELDS if k in hd})
    e["body"] = body(c, dict(kw, **extra), x.get("Size", 0))
    tags = call(c.get_object_tagging, **kw)
    e["tags"] = tags if "error" in tags else {t["Key"]: t["Value"] for t in tags.get("TagSet", [])}
    if lock:
        e["retention"] = plain(call(c.get_object_retention, **kw))
        e["legal_hold"] = plain(call(c.get_object_legal_hold, **kw))
    if "-" in x.get("ETag", ""):
        e["parts"] = {}
        for n in (1, 2, 3):
            ph = call(c.head_object, PartNumber=n, **kw, **extra)
            e["parts"][str(n)] = ph if "error" in ph else {"len": ph.get("ContentLength"), "count": ph.get("PartsCount")}
    return e


def settings(c, bucket):
    out = {}
    for name, fn in [("versioning", c.get_bucket_versioning), ("lifecycle", c.get_bucket_lifecycle_configuration),
                     ("policy", c.get_bucket_policy), ("encryption", c.get_bucket_encryption), ("tagging", c.get_bucket_tagging),
                     ("object_lock", c.get_object_lock_configuration), ("cors", c.get_bucket_cors), ("location", c.get_bucket_location),
                     ("notification", c.get_bucket_notification_configuration), ("replication", c.get_bucket_replication)]:
        r = plain(call(fn, Bucket=bucket))
        if name == "policy" and "Policy" in r:
            r = json.loads(r["Policy"])
        out[name] = r
    return out


def s3(c, ctx):
    top = call(c.list_buckets)
    out = {"buckets": {}, "uploads": {}}
    for b in sorted(x["Name"] for x in top.get("Buckets", [])):
        bm = {"settings": settings(c, b), "versions": {}}
        vers, err = all_versions(c, b)
        if err:
            bm["list_error"] = err
        for marker, x in vers:
            bm["versions"]["%s @ %s" % (x["Key"], x["VersionId"])] = one_version(c, b, marker, x, b == "lock")
        l2 = call(c.list_objects_v2, Bucket=b)
        bm["list"] = l2 if "error" in l2 else [o["Key"] for o in l2.get("Contents", [])]
        l1 = call(c.list_objects, Bucket=b, Delimiter="/")
        bm["list_delimited"] = l1 if "error" in l1 else {"keys": [o["Key"] for o in l1.get("Contents", [])],
                                                        "prefixes": [p["Prefix"] for p in l1.get("CommonPrefixes", [])]}
        out["buckets"][b] = bm
    for name, up in sorted(ctx.pending.items()):
        if not up:
            continue
        kw = {k: v.decode() if isinstance(v, bytes) else v for k, v in s3util.ssec_of(up["key"]).items()}  # ListParts models it as text
        lp = call(c.list_parts, Bucket=up["bucket"], Key=up["key"], UploadId=up["id"], **kw)
        lu = call(c.list_multipart_uploads, Bucket=up["bucket"], Prefix=up["key"])
        out["uploads"][name] = {
            "parts": lp if "error" in lp else {str(p["PartNumber"]): [p["ETag"], p["Size"]] for p in lp.get("Parts", [])},
            "listed": lu if "error" in lu else sorted(u["UploadId"] == up["id"] for u in lu.get("Uploads", []))}
    return out


def credentials(endpoint, ctx):
    """what every identity created during the run may do: behaviour, not admin answers"""
    out = {}
    for label, cred in sorted(ctx.creds.items()):
        u = s3util.client(endpoint, *cred)
        res = {}
        for name, fn, kw in [("list_buckets", u.list_buckets, {}), ("get", u.get_object, {"Bucket": "plain", "Key": "meta"}),
                             ("put", u.put_object, {"Bucket": "cfg", "Key": "probe/" + label, "Body": b"x"}),
                             ("get_cfg", u.get_object, {"Bucket": "cfg", "Key": "private"})]:
            r = call(fn, **kw)
            res[name] = r["error"] if "error" in r else "ok"
            if name == "list_buckets" and res[name] == "ok":
                res[name] = sorted(b["Name"] for b in r.get("Buckets", []))
        if res["put"] == "ok":  # leave no trace in the compared data
            root = s3util.client(endpoint)
            vers = root.list_object_versions(Bucket="cfg", Prefix="probe/" + label)
            for v in vers.get("Versions", []) + vers.get("DeleteMarkers", []):
                root.delete_object(Bucket="cfg", Key=v["Key"], VersionId=v["VersionId"])
        out[label] = res
    for path in ("/cfg/public/hello", "/cfg/private"):
        out["anonymous " + path] = requests.get(endpoint + path, verify=False, timeout=30).status_code
    return out


def everything(server, admin, ctx):
    c = s3util.client(server.endpoint)
    out = {"identities": credentials(server.endpoint, ctx)}
    out.update(s3(c, ctx))
    out["admin"] = admin.dump(ctx) if admin else {}
    return out


def diff(a, b, path="", out=None):
    """flat list of (path, left, right) where two observations differ"""
    out = [] if out is None else out
    if isinstance(a, dict) and isinstance(b, dict):
        for k in sorted(set(a) | set(b), key=str):
            if k not in a:
                out.append((path + "/" + str(k), "<absent>", b[k]))
            elif k not in b:
                out.append((path + "/" + str(k), a[k], "<absent>"))
            else:
                diff(a[k], b[k], path + "/" + str(k), out)
    elif a != b:
        out.append((path or "/", a, b))
    return out
