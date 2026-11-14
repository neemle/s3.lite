"""Batch jobs scenario (DOS-83), run inside the s3lite-oracle-py container.
  batch.py mkq   <Q-ep>                  target bucket bdst (versioned) on the replicate target server
  batch.py gen   <P-ep>                  buckets bsrc / bexp / bkr with objects (P = server under test)
  batch.py state <P-ep> <Q-ep> <out>     what the jobs left behind (versions per bucket, sha of every readable version, SSE headers)
"""
import hashlib
import sys

from botocore.exceptions import ClientError

from fx import cl, dump, err, pattern, put_mp, versions


def mkq(q):
    q.create_bucket(Bucket="bdst")
    q.put_bucket_versioning(Bucket="bdst", VersioningConfiguration={"Status": "Enabled"})


def gen(p):
    p.create_bucket(Bucket="bsrc")
    p.put_bucket_versioning(Bucket="bsrc", VersioningConfiguration={"Status": "Enabled"})
    p.put_object(Bucket="bsrc", Key="rep/a", Body=pattern(1000, 1))
    p.put_object(Bucket="bsrc", Key="rep/b", Body=pattern(300 * 1024, 2), Metadata={"color": "blue"}, ContentType="application/x-feat")
    p.put_object(Bucket="bsrc", Key="rep/tagged", Body=pattern(500, 3), Tagging="k=v")
    p.put_object(Bucket="bsrc", Key="rep/ver", Body=pattern(100, 4))
    p.put_object(Bucket="bsrc", Key="rep/ver", Body=pattern(200, 5))
    put_mp(p, "bsrc", "rep/mp", [5 * 1024 * 1024, 1024])
    p.put_object(Bucket="bsrc", Key="rep/sse", Body=pattern(100 * 1024, 6), ServerSideEncryption="AES256")
    p.put_object(Bucket="bsrc", Key="rep/dm", Body=pattern(100, 7))
    p.delete_object(Bucket="bsrc", Key="rep/dm")
    p.put_object(Bucket="bsrc", Key="other/x", Body=pattern(100, 8))
    p.create_bucket(Bucket="bexp")
    p.put_bucket_versioning(Bucket="bexp", VersioningConfiguration={"Status": "Enabled"})
    for k in ("old-1", "old-2", "keep-1"):
        p.put_object(Bucket="bexp", Key=k, Body=pattern(100, 10))
        p.put_object(Bucket="bexp", Key=k, Body=pattern(120, 11))
    for k, n in (("ver-1", 3), ("ver-2", 2)):
        for i in range(n):
            p.put_object(Bucket="bexp", Key=k, Body=pattern(100 + i, 12 + i))
    p.create_bucket(Bucket="bkr")
    p.put_object(Bucket="bkr", Key="k1", Body=pattern(1000, 20), ServerSideEncryption="AES256")
    p.put_object(Bucket="bkr", Key="k2", Body=pattern(300 * 1024, 21), ServerSideEncryption="AES256")
    put_mp(p, "bkr", "k3", [5 * 1024 * 1024, 2048], ServerSideEncryption="AES256")
    p.put_object(Bucket="bkr", Key="plain", Body=pattern(500, 22))


def vrec(c, b, k, vid):
    r = {}
    try:
        o = c.get_object(Bucket=b, Key=k, VersionId=vid)
        body = o["Body"].read()
        h = o["ResponseMetadata"]["HTTPHeaders"]
        r["sha"] = hashlib.sha256(body).hexdigest()[:12]
        r["len"] = len(body)
        r["head"] = {x: h.get(x) for x in ("etag", "content-type", "x-amz-meta-color", "x-amz-server-side-encryption", "x-amz-tagging-count",
                                           "x-amz-mp-parts-count") if h.get(x) is not None}
    except ClientError as e:
        r["get"] = err(e)
    return r


def state(p, q, out):
    res = {}
    for name, c, b in (("bsrc", p, "bsrc"), ("bexp", p, "bexp"), ("bkr", p, "bkr"), ("bdst", q, "bdst")):
        d = {}
        for kind, v in sorted(versions(c, b), key=lambda kv: (kv[1]["Key"], kv[1].get("Size", -1), kv[1].get("ETag", ""), kv[1]["IsLatest"])):
            e = {"kind": kind, "latest": v["IsLatest"]}
            if kind == "v":
                e.update(vrec(c, b, v["Key"], v["VersionId"]))
            d["%s#%s#%s" % (v["Key"], v.get("Size", "dm"), "L" if v["IsLatest"] else "o")] = e
        res[name] = d
    dump(out, res)


if __name__ == "__main__":
    m = sys.argv[1]
    if m == "mkq":
        mkq(cl(sys.argv[2]))
    elif m == "gen":
        gen(cl(sys.argv[2]))
    elif m == "state":
        state(cl(sys.argv[2]), cl(sys.argv[3]), sys.argv[4])
