"""Populate a (multi-pool) Go reference server with the DOS-83 multipool data set: mp_gen.py <endpoint>
Buckets: plain (unversioned: nested prefixes, large, 3-part multipart, abandoned upload, tags, metadata), ver (versioned: several
versions, delete markers, hard-deleted versions, tags, multipart), susp (suspended: null versions), many (1200 small objects),
manyv (versioned, 800 keys x 1-3 versions, ~100 delete markers), big (one 40 MiB multipart object), empty."""
import concurrent.futures as cf
import os
import sys

from mp_lib import client, log
from common import pattern, pattern_mp

ep = sys.argv[1]
c = client(ep)
MIB = 1024 * 1024
SC = int(os.environ.get("MP_SCALE", "1"))  # divides the object counts (single-pool expansion volume uses a smaller set)


def par(fn, items, n=12):
    with cf.ThreadPoolExecutor(n) as ex:
        for f in [ex.submit(fn, i) for i in items]:
            f.result()


def multipart(bucket, key, sizes, seed, **kw):
    mp = c.create_multipart_upload(Bucket=bucket, Key=key, **kw)
    parts = []
    for i, n in enumerate(sizes, 1):
        r = c.upload_part(Bucket=bucket, Key=key, UploadId=mp["UploadId"], PartNumber=i, Body=pattern_mp(n, seed + i))
        parts.append({"PartNumber": i, "ETag": r["ETag"]})
    c.complete_multipart_upload(Bucket=bucket, Key=key, UploadId=mp["UploadId"], MultipartUpload={"Parts": parts})


for b in ("plain", "ver", "susp", "many", "manyv", "big", "empty"):
    c.create_bucket(Bucket=b)
for b in ("ver", "manyv"):
    c.put_bucket_versioning(Bucket=b, VersioningConfiguration={"Status": "Enabled"})

# ---- plain
c.put_object(Bucket="plain", Key="zero", Body=b"")
c.put_object(Bucket="plain", Key="folder/", Body=b"")
c.put_object(Bucket="plain", Key="uni/ünï/コード/файл.txt", Body=b"unicode key")
c.put_object(Bucket="plain", Key="sp ace+plus%25pct&amp=eq", Body=b"special key")
c.put_object(Bucket="plain", Key="meta", Body=b"m", Metadata={"color": "blue", "n": "1"}, ContentType="text/x-meta", CacheControl="max-age=60")
c.put_object(Bucket="plain", Key="tagged", Body=b"tagged", Tagging="k1=v1&k2=v%202")
c.put_object(Bucket="plain", Key="large-12m", Body=pattern_mp(12 * MIB, 3))
c.put_object(Bucket="plain", Key="large-129k-plus1", Body=pattern(128 * 1024 + 1, 5))
multipart("plain", "mp-3parts", [5 * MIB, 5 * MIB, 1000], 10, Metadata={"kind": "mp"})
ab = c.create_multipart_upload(Bucket="plain", Key="mp-abandoned")
c.upload_part(Bucket="plain", Key="mp-abandoned", UploadId=ab["UploadId"], PartNumber=1, Body=pattern(2000, 99))


def put_plain(i):
    c.put_object(Bucket="plain", Key="d%02d/sub%d/obj-%04d" % (i % 17, i % 3, i), Body=pattern(i * 37 % 5000 + 1, i))


par(put_plain, range(300 // SC))

# ---- ver
for k in range(12):
    for v in range(1 + k % 4):
        c.put_object(Bucket="ver", Key="obj%02d" % k, Body=pattern(100 + 10 * v + k, k * 10 + v), Metadata={"v": str(v)})
vids = {}
for k in range(12):
    vids[k] = [x["VersionId"] for x in c.list_object_versions(Bucket="ver", Prefix="obj%02d" % k)["Versions"]]
for k in (1, 3, 5, 7):
    c.delete_object(Bucket="ver", Key="obj%02d" % k)                              # delete marker on top
for k in (3, 7):
    c.put_object(Bucket="ver", Key="obj%02d" % k, Body=b"resurrected %d" % k)       # recreated after the marker
c.delete_object(Bucket="ver", Key="obj03", VersionId=vids[3][-1])                  # hard-deleted old version
c.delete_object(Bucket="ver", Key="obj11", VersionId=vids[11][0])                  # hard-deleted latest
c.put_object_tagging(Bucket="ver", Key="obj02", Tagging={"TagSet": [{"Key": "env", "Value": "prod"}]})
c.put_object(Bucket="ver", Key="large-ver", Body=pattern_mp(9 * MIB, 77))
c.put_object(Bucket="ver", Key="large-ver", Body=pattern_mp(9 * MIB, 78))
multipart("ver", "mp-ver", [5 * MIB, 5 * MIB, 77], 20)
multipart("ver", "mp-ver", [5 * MIB, 6 * MIB], 30)
c.delete_object(Bucket="ver", Key="mp-ver")
c.put_object(Bucket="ver", Key="dir/a/b/c.txt", Body=b"nested")
c.put_object(Bucket="ver", Key="dir/a/b/d.txt", Body=b"nested2")
c.delete_object(Bucket="ver", Key="dir/a/b/d.txt")

# ---- susp: null versions + versioning suspended
c.put_object(Bucket="susp", Key="before", Body=b"unversioned before")
c.put_bucket_versioning(Bucket="susp", VersioningConfiguration={"Status": "Enabled"})
c.put_object(Bucket="susp", Key="before", Body=b"versioned 1")
c.put_bucket_versioning(Bucket="susp", VersioningConfiguration={"Status": "Suspended"})
c.put_object(Bucket="susp", Key="before", Body=b"null version overwrite")
c.put_object(Bucket="susp", Key="after", Body=b"suspended put")
c.delete_object(Bucket="susp", Key="after")


# ---- many
def put_many(i):
    c.put_object(Bucket="many", Key=("p%d/" % (i % 10) if i % 4 else "") + "k%05d" % i, Body=pattern(i % 700, i))


par(put_many, range(1200 // SC))


# ---- manyv
def put_manyv(i):
    for v in range(1 + i % 3):
        c.put_object(Bucket="manyv", Key="g%d/key-%04d" % (i % 7, i), Body=pattern(i % 300 + v, i + v))
    if i % 8 == 0:
        c.delete_object(Bucket="manyv", Key="g%d/key-%04d" % (i % 7, i))


par(put_manyv, range(800 // SC))

# ---- big (several parts, spans EC blocks)
multipart("big", "big-40m", [10 * MIB] * 4, 40)
log("populated")
