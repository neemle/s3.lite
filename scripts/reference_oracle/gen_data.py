"""Populate a s3.lite server (the reference build) with the oracle data set. Usage: gen_data.py <endpoint>"""
import datetime
import sys

from common import *  # noqa

ep = sys.argv[1]
c = client(ep)
MIB = 1024 * 1024


def mk(bucket, **kw):
    c.create_bucket(Bucket=bucket, **kw)
    log("bucket", bucket)


def ver_on(bucket):
    c.put_bucket_versioning(Bucket=bucket, VersioningConfiguration={"Status": "Enabled"})


def multipart(bucket, key, sizes, seed, **kw):
    mp = c.create_multipart_upload(Bucket=bucket, Key=key, **kw.get("create", {}))
    parts = []
    for i, n in enumerate(sizes, 1):
        r = c.upload_part(Bucket=bucket, Key=key, UploadId=mp["UploadId"], PartNumber=i, Body=pattern_mp(n, seed + i), **kw.get("part", {}))
        parts.append({"PartNumber": i, "ETag": r["ETag"]})
    c.complete_multipart_upload(Bucket=bucket, Key=key, UploadId=mp["UploadId"], MultipartUpload={"Parts": parts})


# ---------------------------------------------------------------- plain (unversioned)
mk("plain")
c.put_object(Bucket="plain", Key="small-100", Body=pattern(100, 1))
c.put_object(Bucket="plain", Key="small-1k", Body=pattern(1024, 2), ContentType="text/plain")
c.put_object(Bucket="plain", Key="zero", Body=b"")
c.put_object(Bucket="plain", Key="folder/", Body=b"")
c.put_object(Bucket="plain", Key="folder/nested/file.bin", Body=pattern(5000, 3))
c.put_object(Bucket="plain", Key="large-300k", Body=pattern(300 * 1024, 4), ContentType="application/octet-stream")
c.put_object(Bucket="plain", Key="large-129k-plus1", Body=pattern(128 * 1024 + 1, 5))
c.put_object(Bucket="plain", Key="uni/ünï/コード/файл.txt", Body=b"unicode key")
c.put_object(Bucket="plain", Key="sp ace+plus%25pct&amp=eq", Body=b"special key")
c.put_object(Bucket="plain", Key="meta-ascii", Body=b"m", Metadata={"color": "blue", "n": "1"},
             CacheControl="max-age=60", ContentDisposition='attachment; filename="x.bin"', ContentEncoding="identity",
             ContentLanguage="en", Expires=datetime.datetime(2030, 1, 2, 3, 4, 5))
# raw header values: UTF-8 unicode and arbitrary non-UTF-8 bytes (hand-signed request, see common.put_raw)
for key, hdr in [("meta-raw-utf8", {"x-amz-meta-uni": "héllo-コード".encode("utf-8")}),
                 ("meta-raw-bin", {"x-amz-meta-bin": b"\xff\xfe\xe9\x80ab"}),
                 ("meta-raw-latin1", {"x-amz-meta-lat": "café".encode("latin-1")})]:
    r = put_raw(ep, "plain", key, b"raw metadata " + key.encode(), hdr)
    log("raw metadata put", key, "->", r.status_code, r.text[:160].replace(chr(10), " "))
c.put_object(Bucket="plain", Key="tagged", Body=b"tagged", Tagging="k1=v1&k2=v%202")
c.put_object_tagging(Bucket="plain", Key="small-1k", Tagging={"TagSet": [{"Key": "env", "Value": "prod"}, {"Key": "a.b:c/d=e+f-g@h", "Value": "v 1_2"}]})
try:
    c.put_object_tagging(Bucket="plain", Key="zero", Tagging={"TagSet": [{"Key": chr(0xe4), "Value": chr(0xf6)}]})
except Exception as e:
    log("unicode tag rejected:", e)
c.put_object(Bucket="plain", Key="storage-class", Body=b"rr", StorageClass="REDUCED_REDUNDANCY")
multipart("plain", "mp-3parts", [5 * MIB, 5 * MIB, 1000], 10, create={"Metadata": {"kind": "mp"}, "ContentType": "application/x-mp"})
# an abandoned multipart upload stays in the multipart directory of the system volume
ab = c.create_multipart_upload(Bucket="plain", Key="mp-abandoned")
c.upload_part(Bucket="plain", Key="mp-abandoned", UploadId=ab["UploadId"], PartNumber=1, Body=pattern(2000, 99))
c.put_bucket_policy(Bucket="plain", Policy='{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":{"AWS":["*"]},"Action":["s3:GetObject"],"Resource":["arn:aws:s3:::plain/folder/*"]}]}')
c.put_bucket_tagging(Bucket="plain", Tagging={"TagSet": [{"Key": "team", "Value": "oracle"}]})
c.put_bucket_cors(Bucket="plain", CORSConfiguration={"CORSRules": [{"AllowedMethods": ["GET"], "AllowedOrigins": ["https://example.com"], "AllowedHeaders": ["*"], "MaxAgeSeconds": 600}]})

# ---------------------------------------------------------------- ver (versioned)
mk("ver")
ver_on("ver")
for i in range(3):
    c.put_object(Bucket="ver", Key="obj1", Body=pattern(100 + i, 20 + i), Metadata={"gen": str(i)})
c.put_object(Bucket="ver", Key="obj2", Body=b"obj2 v1")
c.put_object(Bucket="ver", Key="obj2", Body=b"obj2 v2 larger " * 20000)   # 300 KB, not inline
c.delete_object(Bucket="ver", Key="obj2")                                   # delete marker is latest
vids = [c.put_object(Bucket="ver", Key="obj3", Body=pattern(50 + i, 30 + i))["VersionId"] for i in range(3)]
c.delete_object(Bucket="ver", Key="obj3", VersionId=vids[1])               # hard-delete the middle version
dm = c.delete_object(Bucket="ver", Key="obj3")                             # delete marker on top
c.delete_object(Bucket="ver", Key="obj3", VersionId=dm["VersionId"])       # ... then remove that marker again
c.put_object(Bucket="ver", Key="obj4", Body=b"only to be deleted")
c.delete_object(Bucket="ver", Key="obj4")
c.delete_object(Bucket="ver", Key="obj4")                                   # two delete markers
multipart("ver", "mpver", [5 * MIB, 5 * MIB, 4321], 40)
c.put_object(Bucket="ver", Key="mpver", Body=b"second version of the multipart key")
v = c.put_object(Bucket="ver", Key="tagged-ver", Body=b"tv1")["VersionId"]
c.put_object_tagging(Bucket="ver", Key="tagged-ver", VersionId=v, Tagging={"TagSet": [{"Key": "a", "Value": "b"}]})
c.put_object(Bucket="ver", Key="tagged-ver", Body=b"tv2")
c.copy_object(Bucket="ver", Key="copied", CopySource={"Bucket": "plain", "Key": "small-1k"}, MetadataDirective="COPY")

# null version, then versioning enabled, then suspended
mk("nullver")
c.put_object(Bucket="nullver", Key="k", Body=b"pre-versioning (null version)")
ver_on("nullver")
c.put_object(Bucket="nullver", Key="k", Body=b"after enabling")
c.put_bucket_versioning(Bucket="nullver", VersioningConfiguration={"Status": "Suspended"})
c.put_object(Bucket="nullver", Key="k", Body=b"suspended null overwrite")
c.put_object(Bucket="nullver", Key="k2", Body=b"suspended new key")

# ---------------------------------------------------------------- lock
c.create_bucket(Bucket="lock", ObjectLockEnabledForBucket=True)
log("bucket lock")
c.put_object_lock_configuration(Bucket="lock", ObjectLockConfiguration={"ObjectLockEnabled": "Enabled", "Rule": {"DefaultRetention": {"Mode": "GOVERNANCE", "Days": 1}}})
c.put_object(Bucket="lock", Key="default-retained", Body=b"default retention")
c.put_object(Bucket="lock", Key="compliance", Body=b"compliance retained", ObjectLockMode="COMPLIANCE",
             ObjectLockRetainUntilDate=datetime.datetime(2030, 6, 1, 0, 0, 0))
c.put_object(Bucket="lock", Key="legal-hold", Body=b"legal hold", ObjectLockLegalHoldStatus="ON")
c.put_object(Bucket="lock", Key="legal-hold-lg", Body=pattern(200 * 1024, 7), ObjectLockLegalHoldStatus="ON")

# lifecycle
mk("lifecycle")
ver_on("lifecycle")
c.put_object(Bucket="lifecycle", Key="logs/a", Body=b"a")
c.put_object(Bucket="lifecycle", Key="logs/a", Body=b"a2")
c.put_bucket_lifecycle_configuration(Bucket="lifecycle", LifecycleConfiguration={"Rules": [
    {"ID": "expire-logs", "Status": "Enabled", "Filter": {"Prefix": "logs/"}, "Expiration": {"Days": 365},
     "NoncurrentVersionExpiration": {"NoncurrentDays": 30}},
    {"ID": "dm", "Status": "Enabled", "Filter": {"Prefix": "d/"}, "Expiration": {"ExpiredObjectDeleteMarker": True}},
    {"ID": "tagged", "Status": "Disabled", "Filter": {"Tag": {"Key": "k", "Value": "v"}}, "Expiration": {"Days": 10}}]})
c.put_bucket_encryption(Bucket="lifecycle", ServerSideEncryptionConfiguration={"Rules": [{"ApplyServerSideEncryptionByDefault": {"SSEAlgorithm": "AES256"}}]})
c.put_object(Bucket="lifecycle", Key="default-encrypted", Body=b"default sse-s3 encrypted")
c.put_bucket_tagging(Bucket="lifecycle", Tagging={"TagSet": [{"Key": "lifecycle", "Value": "yes"}]})

# ---------------------------------------------------------------- sse
mk("sse")
key = b"0123456789abcdef0123456789abcdef"
ssec = {"SSECustomerAlgorithm": "AES256", "SSECustomerKey": key}
c.put_object(Bucket="sse", Key="ssec-small", Body=b"sse-c small payload", **ssec)
c.put_object(Bucket="sse", Key="ssec-large", Body=pattern(300 * 1024, 8), **ssec)
c.put_object(Bucket="sse", Key="sses3-small", Body=b"sse-s3 small payload", ServerSideEncryption="AES256")
c.put_object(Bucket="sse", Key="sses3-large", Body=pattern(300 * 1024, 9), ServerSideEncryption="AES256")
if "--big" in sys.argv:  # 10 MiB of incompressible ciphertext: only in the local (not committed) scenario
    multipart("sse", "ssec-mp", [5 * MIB, 5 * MIB, 777], 60, create=ssec, part=ssec)

mk("empty")
log("data generation done")
