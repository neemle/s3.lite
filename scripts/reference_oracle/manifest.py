"""Capture everything an S3 client can see on a server into a JSON manifest.
Usage: manifest.py <endpoint> <out.json>   (works against the reference server and ours alike)
"""
import json
import sys

from botocore.exceptions import ClientError

from common import *  # noqa

ep, out = sys.argv[1], sys.argv[2]
c = client(ep)
KEY = b"0123456789abcdef0123456789abcdef"
SSEC = {"SSECustomerAlgorithm": "AES256", "SSECustomerKey": KEY}
SKIP_HDR = {"date", "x-amz-request-id", "x-amz-id-2", "server", "connection", "vary", "accept-ranges", "x-xss-protection",
            "strict-transport-security", "x-content-type-options", "content-security-policy", "x-minio-deployment-id", "x-s3lite-deployment-id", "keep-alive",
            "transfer-encoding", "x-ratelimit-limit", "x-ratelimit-remaining"}


def call(fn, *a, **kw):
    try:
        r = fn(*a, **kw)
    except ClientError as e:
        return {"__error__": e.response.get("Error", {}).get("Code"), "__status__": e.response["ResponseMetadata"]["HTTPStatusCode"]}
    except Exception as e:  # noqa
        return {"__error__": type(e).__name__ + ": " + str(e)[:200]}
    return r


def clean(o):
    """JSON-safe copy without volatile response metadata."""
    if isinstance(o, dict):
        d = {}
        for k, v in o.items():
            if k == "ResponseMetadata":
                h = {hk: hv for hk, hv in v.get("HTTPHeaders", {}).items() if hk.lower() not in SKIP_HDR}
                d["__headers__"] = h
                d["__status__"] = v.get("HTTPStatusCode")
            elif k == "Body":
                continue
            else:
                d[k] = clean(v)
        return d
    if isinstance(o, (list, tuple)):
        return [clean(x) for x in o]
    if hasattr(o, "isoformat"):
        return o.isoformat()
    if isinstance(o, bytes):
        return {"__bytes__": o.hex()}
    return o


def body_info(bucket, key, vid, extra):
    kw = dict(Bucket=bucket, Key=key, **extra)
    if vid:
        kw["VersionId"] = vid
    r = call(c.get_object, **kw)
    if "__error__" in r:
        return r
    data = r["Body"].read()
    info = {"len": len(data), "sha256": sha(data), "etag": r.get("ETag")}
    if len(data) > 20:
        rr = call(c.get_object, Range="bytes=5-15", **kw)
        info["range_5_15"] = rr["Body"].read().hex() if "Body" in rr else rr
        rr = call(c.get_object, Range="bytes=-7", **kw)
        info["range_suffix7"] = rr["Body"].read().hex() if "Body" in rr else rr
    return info


m = {"buckets": {}}
m["list_buckets"] = clean([b["Name"] for b in call(c.list_buckets).get("Buckets", [])])
for b in sorted(x["Name"] for x in call(c.list_buckets).get("Buckets", [])):
    bm = {}
    for name, fn in [("versioning", c.get_bucket_versioning), ("lifecycle", c.get_bucket_lifecycle_configuration), ("policy", c.get_bucket_policy),
                     ("encryption", c.get_bucket_encryption), ("tagging", c.get_bucket_tagging), ("object_lock", c.get_object_lock_configuration),
                     ("cors", c.get_bucket_cors), ("location", c.get_bucket_location), ("notification", c.get_bucket_notification_configuration),
                     ("replication", c.get_bucket_replication)]:
        bm[name] = clean(call(fn, Bucket=b))
    # all versions
    vers, km, vm = [], None, None
    while True:
        kw = {"Bucket": b, "MaxKeys": 7}
        if km is not None:
            kw["KeyMarker"], kw["VersionIdMarker"] = km, vm
        r = call(c.list_object_versions, **kw)
        if "__error__" in r:
            bm["list_versions_error"] = r
            break
        vers += [("v", x) for x in r.get("Versions", [])] + [("d", x) for x in r.get("DeleteMarkers", [])]
        if not r.get("IsTruncated"):
            break
        km, vm = r.get("NextKeyMarker"), r.get("NextVersionIdMarker")
    bm["versions"] = []
    for kind, x in sorted(vers, key=lambda t: (t[1]["Key"], -t[1]["LastModified"].timestamp(), t[1]["VersionId"])):
        e = clean(x)
        key, vid = x["Key"], x["VersionId"]
        vparam = None if vid == "null" and False else vid
        e["kind"] = kind
        if kind == "v":
            extra = SSEC if b == "sse" and key.startswith("ssec") else {}
            hd = call(c.head_object, Bucket=b, Key=key, VersionId=vparam, **extra)
            e["head"] = clean(hd)
            e["body"] = body_info(b, key, vparam, extra)
            e["tags"] = clean(call(c.get_object_tagging, Bucket=b, Key=key, VersionId=vparam))
            if b == "lock":
                e["retention"] = clean(call(c.get_object_retention, Bucket=b, Key=key, VersionId=vparam))
                e["legal_hold"] = clean(call(c.get_object_legal_hold, Bucket=b, Key=key, VersionId=vparam))
            if "mp" in key:
                e["part_heads"] = [clean(call(c.head_object, Bucket=b, Key=key, VersionId=vparam, PartNumber=n, **extra)) for n in (1, 2, 3)]
        else:
            e["head"] = clean(call(c.head_object, Bucket=b, Key=key, VersionId=vparam))
        bm["versions"].append(e)
    # plain listings
    lv1 = call(c.list_objects, Bucket=b)
    bm["list_v1"] = clean([(o["Key"], o["ETag"], o["Size"], o["LastModified"]) for o in lv1.get("Contents", [])]) if "Contents" in lv1 else clean(lv1)
    lv2 = call(c.list_objects_v2, Bucket=b, Delimiter="/")
    bm["list_v2_delim"] = clean({"keys": [o["Key"] for o in lv2.get("Contents", [])], "prefixes": [p["Prefix"] for p in lv2.get("CommonPrefixes", [])]}) if "__error__" not in lv2 else lv2
    lv2 = call(c.list_objects_v2, Bucket=b, Prefix="folder/", StartAfter="folder/")
    bm["list_v2_prefix"] = clean([o["Key"] for o in lv2.get("Contents", [])]) if "__error__" not in lv2 else lv2
    # multipart uploads are listed only for an exact key prefix, so ask for the known key as well as the empty prefix
    bm["uploads"] = []
    for pre in ("", "mp-abandoned"):
        mu = call(c.list_multipart_uploads, Bucket=b, Prefix=pre)
        for u in mu.get("Uploads", []):
            lp = call(c.list_parts, Bucket=b, Key=u["Key"], UploadId=u["UploadId"])
            bm["uploads"].append({"prefix": pre, "key": u["Key"], "initiated": clean(u.get("Initiated")), "parts": clean(lp.get("Parts", []))})
    m["buckets"][b] = bm

# ---- IAM visible through S3 (signing in as the users created through the admin API)
iam = {}
for label, ak, sk in [("oracleuser", "oracleuser", "oraclesecret123"), ("oracleuser2_group_readonly", "oracleuser2", "oraclesecret456"),
                      ("disabled", "oracledisabled", "oraclesecret789"), ("svcacct", "ORACLESVCACCT0001", "oraclesvcsecret0001"),
                      ("rootsvc", "ORACLEROOTSVC0001", "oraclerootsvc0001x"), ("badsecret", "oracleuser", "wrong-secret")]:
    u = client(ep, ak, sk)
    iam[label] = {}
    r = call(u.get_object, Bucket="plain", Key="small-100")
    iam[label]["get_plain"] = r.get("__error__") or r["ResponseMetadata"]["HTTPStatusCode"]
    r = call(u.put_object, Bucket="plain", Key="iam-probe-" + label, Body=b"x")
    iam[label]["put_plain"] = r.get("__error__") or r["ResponseMetadata"]["HTTPStatusCode"]
    if "__error__" not in r:
        c.delete_object(Bucket="plain", Key="iam-probe-" + label)  # plain is unversioned: leaves no trace in the data set
    r = call(u.get_object, Bucket="ver", Key="obj1")
    iam[label]["get_ver"] = r.get("__error__") or r["ResponseMetadata"]["HTTPStatusCode"]
    r = call(u.list_buckets)
    iam[label]["list_buckets"] = r.get("__error__") or sorted(b["Name"] for b in r.get("Buckets", []))
m["iam"] = iam
# anonymous access through the bucket policy
import requests  # noqa: E402

anon = {}
for path in ["/plain/folder/nested/file.bin", "/plain/small-100"]:
    anon[path] = requests.get(ep + path, verify=False).status_code
m["anonymous"] = anon

with open(out, "w", encoding="utf-8") as f:
    json.dump(m, f, indent=1, sort_keys=True, ensure_ascii=False)
log("manifest written", out)
