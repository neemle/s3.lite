"""Everything an S3 client sees on a (multi-pool) server: mp_manifest.py <endpoint> <out.json>
Per bucket: ListObjectsV2 (several page sizes, with delimiter, with prefix, start-after), ListObjects v1 (marker pagination),
ListObjectVersions (page size 1 and 53, prefix, delimiter), multipart uploads, and HEAD + GET (sha256) + tags of every version.
Order of the lists is kept (it is part of the contract); only per-request volatile headers are dropped."""
import concurrent.futures as cf
import hashlib
import json
import sys

from botocore.exceptions import ClientError

from mp_lib import admin_json, client, log

ep, out = sys.argv[1], sys.argv[2]
c = client(ep)
SKIP = {"date", "x-amz-request-id", "x-amz-id-2", "server", "connection", "vary", "accept-ranges", "x-xss-protection", "strict-transport-security",
        "x-content-type-options", "content-security-policy", "x-minio-deployment-id", "keep-alive", "transfer-encoding", "x-ratelimit-limit",
        "x-ratelimit-remaining"}


def call(fn, **kw):
    try:
        return fn(**kw)
    except ClientError as e:
        return {"__error__": e.response.get("Error", {}).get("Code"), "__status__": e.response["ResponseMetadata"]["HTTPStatusCode"]}
    except Exception as e:  # noqa
        return {"__error__": type(e).__name__ + ": " + str(e)[:200]}


def ts(x):
    return x.isoformat() if hasattr(x, "isoformat") else x


def hdrs(r):
    return {k: v for k, v in r.get("ResponseMetadata", {}).get("HTTPHeaders", {}).items() if k.lower() not in SKIP}


def list_v2(b, **kw):
    keys, pre, tok, pages = [], [], None, 0
    while True:
        a = dict(Bucket=b, **kw)
        if tok:
            a["ContinuationToken"] = tok
        r = call(c.list_objects_v2, **a)
        if "__error__" in r:
            return r
        pages += 1
        keys += [[o["Key"], o["ETag"], o["Size"], ts(o["LastModified"]), o.get("StorageClass")] for o in r.get("Contents", [])]
        pre += [p["Prefix"] for p in r.get("CommonPrefixes", [])]
        if not r.get("IsTruncated"):
            return {"keys": keys, "prefixes": pre, "pages": pages}
        tok = r["NextContinuationToken"]


def list_v1(b, **kw):
    keys, pre, marker = [], [], None
    while True:
        a = dict(Bucket=b, **kw)
        if marker:
            a["Marker"] = marker
        r = call(c.list_objects, **a)
        if "__error__" in r:
            return r
        keys += [[o["Key"], o["ETag"], o["Size"], ts(o["LastModified"])] for o in r.get("Contents", [])]
        pre += [p["Prefix"] for p in r.get("CommonPrefixes", [])]
        if not r.get("IsTruncated"):
            return {"keys": keys, "prefixes": pre}
        marker = r.get("NextMarker") or keys[-1][0]


def list_versions(b, **kw):
    ents, pre, km, vm, pages = [], [], None, None, 0
    while True:
        a = dict(Bucket=b, **kw)
        if km is not None:
            a["KeyMarker"], a["VersionIdMarker"] = km, vm
        r = call(c.list_object_versions, **a)
        if "__error__" in r:
            return r
        pages += 1
        # Versions and DeleteMarkers are two lists in the XML; both are kept page by page
        ents.append({"v": [[o["Key"], o["VersionId"], o["IsLatest"], ts(o["LastModified"]), o["ETag"], o["Size"]] for o in r.get("Versions", [])],
                     "d": [[o["Key"], o["VersionId"], o["IsLatest"], ts(o["LastModified"])] for o in r.get("DeleteMarkers", [])]})
        pre += [p["Prefix"] for p in r.get("CommonPrefixes", [])]
        if not r.get("IsTruncated"):
            return {"pages": ents, "prefixes": pre, "npages": pages}
        km, vm = r.get("NextKeyMarker"), r.get("NextVersionIdMarker")


def one(arg):
    b, key, vid, dm = arg
    kw = dict(Bucket=b, Key=key, VersionId=vid)
    h = call(c.head_object, **kw)
    e = {"key": key, "vid": vid}
    e["head"] = h if "__error__" in h else hdrs(h)
    if dm:
        return e
    r = call(c.get_object, **kw)
    if "__error__" in r:
        e["get"] = r
    else:
        body = r["Body"].read()
        e["get"] = {"len": len(body), "sha256": hashlib.sha256(body).hexdigest(), "etag": r.get("ETag")}
        if len(body) > 20:
            rr = call(c.get_object, Range="bytes=5-15", **kw)
            e["get"]["range"] = rr["Body"].read().hex() if "Body" in rr else rr
    t = call(c.get_object_tagging, **kw)
    e["tags"] = t.get("TagSet", t)
    return e


m = {"buckets": {}}
bl = call(c.list_buckets)
m["list_buckets"] = [b["Name"] for b in bl.get("Buckets", [])]
for b in sorted(m["list_buckets"]):
    bm = {}
    bm["versioning"] = call(c.get_bucket_versioning, Bucket=b).get("Status")
    bm["v2_all"] = list_v2(b, MaxKeys=1000)
    bm["v2_p97"] = list_v2(b, MaxKeys=97)
    bm["v2_p1"] = list_v2(b, MaxKeys=1) if len(bm["v2_all"].get("keys", [])) < 60 else None
    bm["v2_delim"] = list_v2(b, Delimiter="/", MaxKeys=5)
    bm["v2_delim_pre"] = {p: list_v2(b, Delimiter="/", Prefix=p, MaxKeys=7) for p in bm["v2_delim"].get("prefixes", [])[:20]}
    bm["v2_prefix"] = list_v2(b, Prefix="p1/", MaxKeys=13)
    bm["v2_startafter"] = list_v2(b, StartAfter="g3/", MaxKeys=50)
    bm["v1_p50"] = list_v1(b, MaxKeys=50)
    bm["v1_delim"] = list_v1(b, Delimiter="/", MaxKeys=3)
    bm["ver_p53"] = list_versions(b, MaxKeys=53)
    bm["ver_p1"] = list_versions(b, MaxKeys=1) if b not in ("many", "manyv", "plain") else None
    bm["ver_delim"] = list_versions(b, Delimiter="/", MaxKeys=4)
    bm["ver_prefix"] = list_versions(b, Prefix="obj0", MaxKeys=5)
    mu = call(c.list_multipart_uploads, Bucket=b)
    bm["uploads"] = [[u["Key"], u["UploadId"] is not None] for u in mu.get("Uploads", [])]
    vs = list_versions(b, MaxKeys=1000)
    items = []
    for pg in vs.get("pages", []):
        items += [(b, k[0], k[1], False) for k in pg["v"]] + [(b, k[0], k[1], True) for k in pg["d"]]
    log("bucket", b, "versions", len(items))
    with cf.ThreadPoolExecutor(12) as ex:
        res = list(ex.map(one, items))
    bm["objects"] = sorted(res, key=lambda e: (e["key"], e["vid"]))
    m["buckets"][b] = bm
json.dump(m, open(out, "w"), indent=1, sort_keys=True, ensure_ascii=False)
log("manifest written", out)
