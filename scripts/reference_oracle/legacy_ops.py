"""Mutations on a legacy (xl.json) volume, run against the Go reference and the Rust port alike (oracle_run.sh legacy-ops).
Usage: legacy_ops.py <endpoint> <out.json>. Records the outcome (status / error code, body hashes) of every step; the data set
afterwards is captured by manifest.py. Buckets: plain (unversioned, xl.json objects), sse (xl.json SSE-C / SSE-S3 objects).
"""
import json
import sys

from botocore.exceptions import ClientError

from common import *  # noqa

ep, out = sys.argv[1], sys.argv[2]
c = client(ep)
KEY = b"0123456789abcdef0123456789abcdef"
SSEC = {"SSECustomerAlgorithm": "AES256", "SSECustomerKey": KEY}
res = {}


def step(name, fn, *a, **kw):
    try:
        r = fn(*a, **kw)
        o = {"status": r["ResponseMetadata"]["HTTPStatusCode"]}
        if "Body" in r:
            d = r["Body"].read()
            o["len"], o["sha256"] = len(d), sha(d)
        for k in ("ETag", "VersionId", "DeleteMarker", "ContentLength"):
            if k in r:
                o[k] = r[k] if k != "VersionId" or r[k] == "null" else "<uuid>"
        if "CopyObjectResult" in r:
            o["ETag"] = r["CopyObjectResult"]["ETag"]
        if "Versions" in r or "DeleteMarkers" in r:
            o["versions"] = sorted((v["Key"], v["IsLatest"], v["Size"]) for v in r.get("Versions", []))
            o["markers"] = sorted((v["Key"], v["IsLatest"]) for v in r.get("DeleteMarkers", []))
        if "Contents" in r:
            o["keys"] = [(v["Key"], v["Size"]) for v in r["Contents"]]
        if "TagSet" in r:
            o["tags"] = sorted((t["Key"], t["Value"]) for t in r["TagSet"])
        if "Metadata" in r:
            o["meta"] = r["Metadata"]
        res[name] = o
    except ClientError as e:
        res[name] = {"error": e.response.get("Error", {}).get("Code"), "status": e.response["ResponseMetadata"]["HTTPStatusCode"]}
    except Exception as e:  # noqa
        res[name] = {"exception": type(e).__name__ + ": " + str(e)[:200]}


# --- unversioned bucket, legacy objects
step("get-mp-before", c.get_object, Bucket="plain", Key="mp-3parts")
step("get-mp-part2", c.get_object, Bucket="plain", Key="mp-3parts", PartNumber=2)
step("get-mp-range-cross-part", c.get_object, Bucket="plain", Key="mp-3parts", Range="bytes=5242000-5243000")
step("get-300k-range", c.get_object, Bucket="plain", Key="large-300k", Range="bytes=100000-200000")
step("head-300k", c.head_object, Bucket="plain", Key="large-300k")
step("put-tags-300k", c.put_object_tagging, Bucket="plain", Key="large-300k", Tagging={"TagSet": [{"Key": "k1", "Value": "v1"}]})
step("get-tags-300k", c.get_object_tagging, Bucket="plain", Key="large-300k")
step("get-300k-after-tags", c.get_object, Bucket="plain", Key="large-300k")
step("put-tags-small", c.put_object_tagging, Bucket="plain", Key="small-1k", Tagging={"TagSet": [{"Key": "a", "Value": "b"}]})
step("get-small-after-tags", c.get_object, Bucket="plain", Key="small-1k")
step("copy-self-meta", c.copy_object, Bucket="plain", Key="small-100", CopySource={"Bucket": "plain", "Key": "small-100"},
     MetadataDirective="REPLACE", Metadata={"m": "replaced"})
step("head-small-100", c.head_object, Bucket="plain", Key="small-100")
step("copy-legacy-300k", c.copy_object, Bucket="plain", Key="copy-of-300k", CopySource={"Bucket": "plain", "Key": "large-300k"})
step("get-copy-300k", c.get_object, Bucket="plain", Key="copy-of-300k")
step("copy-legacy-mp", c.copy_object, Bucket="plain", Key="copy-of-mp", CopySource={"Bucket": "plain", "Key": "mp-3parts"})
step("get-copy-mp", c.get_object, Bucket="plain", Key="copy-of-mp")
step("put-overwrite-1k", c.put_object, Bucket="plain", Key="small-1k", Body=pattern(2000, 9))
step("get-overwritten-1k", c.get_object, Bucket="plain", Key="small-1k")
step("put-overwrite-300k", c.put_object, Bucket="plain", Key="large-300k", Body=pattern(400000, 3))
step("get-overwritten-300k", c.get_object, Bucket="plain", Key="large-300k")
step("delete-small-100", c.delete_object, Bucket="plain", Key="small-100")
step("get-deleted-small-100", c.get_object, Bucket="plain", Key="small-100")
step("delete-mp", c.delete_object, Bucket="plain", Key="mp-3parts")
step("get-deleted-mp", c.get_object, Bucket="plain", Key="mp-3parts")
step("delete-multi", c.delete_objects, Bucket="plain", Delete={"Objects": [{"Key": "tagged"}, {"Key": "zero"}, {"Key": "nonexistent"}]})
step("list-after-deletes", c.list_objects_v2, Bucket="plain")
# multipart upload completed over a legacy key
mu = c.create_multipart_upload(Bucket="plain", Key="meta-ascii")
p1 = c.upload_part(Bucket="plain", Key="meta-ascii", UploadId=mu["UploadId"], PartNumber=1, Body=pattern(5 * 1024 * 1024, 1))
p2 = c.upload_part(Bucket="plain", Key="meta-ascii", UploadId=mu["UploadId"], PartNumber=2, Body=pattern(1000, 2))
step("complete-mp-over-legacy", c.complete_multipart_upload, Bucket="plain", Key="meta-ascii", UploadId=mu["UploadId"],
     MultipartUpload={"Parts": [{"ETag": p1["ETag"], "PartNumber": 1}, {"ETag": p2["ETag"], "PartNumber": 2}]})
step("get-mp-over-legacy", c.get_object, Bucket="plain", Key="meta-ascii")
# --- versioning enabled on a bucket holding legacy objects: the legacy object becomes the null version
step("enable-versioning", c.put_bucket_versioning, Bucket="plain", VersioningConfiguration={"Status": "Enabled"})
step("versions-before", c.list_object_versions, Bucket="plain")
step("put-new-over-legacy-null", c.put_object, Bucket="plain", Key="large-129k-plus1", Body=pattern(5000, 5))
step("get-null-old", c.get_object, Bucket="plain", Key="large-129k-plus1", VersionId="null")
step("get-latest", c.get_object, Bucket="plain", Key="large-129k-plus1")
step("versions-after-put", c.list_object_versions, Bucket="plain", Prefix="large-129k")
step("delete-marker-over-legacy", c.delete_object, Bucket="plain", Key="small-1k")
step("delete-marker-over-legacy-2", c.delete_object, Bucket="plain", Key="meta-raw-utf8")
step("get-null-meta-raw-utf8", c.get_object, Bucket="plain", Key="meta-raw-utf8", VersionId="null")
step("delete-null-version", c.delete_object, Bucket="plain", Key="meta-raw-utf8", VersionId="null")
step("get-after-delete-null", c.get_object, Bucket="plain", Key="meta-raw-utf8", VersionId="null")
step("tags-on-null-legacy", c.put_object_tagging, Bucket="plain", Key="storage-class", VersionId="null",
     Tagging={"TagSet": [{"Key": "n", "Value": "1"}]})
step("get-tags-null-legacy", c.get_object_tagging, Bucket="plain", Key="storage-class", VersionId="null")
step("get-storage-class", c.get_object, Bucket="plain", Key="storage-class")
step("versions-final", c.list_object_versions, Bucket="plain")
# --- sse bucket
step("sse-get-ssec-small", c.get_object, Bucket="sse", Key="ssec-small", **SSEC)
step("sse-get-ssec-large", c.get_object, Bucket="sse", Key="ssec-large", **SSEC)
step("sse-get-ssec-nokey", c.get_object, Bucket="sse", Key="ssec-small")
step("sse-get-s3-small", c.get_object, Bucket="sse", Key="sses3-small")
step("sse-get-s3-large", c.get_object, Bucket="sse", Key="sses3-large")
step("sse-copy-s3", c.copy_object, Bucket="sse", Key="sses3-copy", CopySource={"Bucket": "sse", "Key": "sses3-large"})
step("sse-get-s3-copy", c.get_object, Bucket="sse", Key="sses3-copy")
step("sse-copy-ssec", c.copy_object, Bucket="sse", Key="ssec-copy", CopySource={"Bucket": "sse", "Key": "ssec-large"},
     CopySourceSSECustomerAlgorithm="AES256", CopySourceSSECustomerKey=KEY, **SSEC)
step("sse-get-ssec-copy", c.get_object, Bucket="sse", Key="ssec-copy", **SSEC)
step("sse-delete-s3-small", c.delete_object, Bucket="sse", Key="sses3-small")
json.dump(res, open(out, "w"), indent=1, sort_keys=True)
log("ops written", out, len(res))
