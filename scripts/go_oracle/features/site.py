"""Site replication scenario (DOS-83), run inside the silo-oracle-py container.
  site.py seed   <S1-ep>                    pre-existing bucket/objects on S1 (before sr-add)
  site.py ops    <A-ep> <B-ep> <tag>        changes made on A (buckets, objects, bucket config); waits until B has them
  site.py record <S1-ep> <S2-ep> <out.json> state of both sites (buckets, versions, policies, tags, lifecycle)
"""
import hashlib
import json
import sys
import time

from botocore.exceptions import ClientError

from fx import cl, dump, err, pattern, put_mp, versions, wait_for

POLICY = json.dumps({"Version": "2012-10-17", "Statement": [{"Effect": "Allow", "Principal": {"AWS": ["*"]}, "Action": ["s3:GetObject"],
                                                              "Resource": ["arn:aws:s3:::%s/*"]}]})
LC = {"Rules": [{"ID": "exp", "Status": "Enabled", "Filter": {"Prefix": "tmp/"}, "Expiration": {"Days": 30}}]}


def seed(c):
    c.create_bucket(Bucket="siteb")
    c.put_bucket_versioning(Bucket="siteb", VersioningConfiguration={"Status": "Enabled"})
    c.put_object(Bucket="siteb", Key="pre/a", Body=pattern(1000, 1))
    c.put_object(Bucket="siteb", Key="pre/b", Body=pattern(100 * 1024, 2), Metadata={"k": "v"})
    c.put_bucket_tagging(Bucket="siteb", Tagging={"TagSet": [{"Key": "env", "Value": "pre"}]})
    c.put_bucket_policy(Bucket="siteb", Policy=POLICY % "siteb")
    c.put_bucket_lifecycle_configuration(Bucket="siteb", LifecycleConfiguration=LC)


def ops(a, b, tag):
    bk = "site-" + tag
    a.create_bucket(Bucket=bk)
    a.put_bucket_versioning(Bucket=bk, VersioningConfiguration={"Status": "Enabled"})
    a.put_bucket_tagging(Bucket=bk, Tagging={"TagSet": [{"Key": "from", "Value": tag}]})
    a.put_bucket_policy(Bucket=bk, Policy=POLICY % bk)
    a.put_bucket_lifecycle_configuration(Bucket=bk, LifecycleConfiguration=LC)
    wait_for(lambda: bk in [x["Name"] for x in b.list_buckets()["Buckets"]], 60, 2)
    a.put_object(Bucket=bk, Key="o/1", Body=pattern(1024, 11))
    put_mp(a, bk, "o/mp", [5 * 1024 * 1024, 100])
    a.put_object(Bucket=bk, Key="o/sse", Body=pattern(2048, 12), ServerSideEncryption="AES256")
    a.put_object(Bucket="siteb", Key="from-" + tag, Body=pattern(500, 13))
    a.delete_object(Bucket="siteb", Key="pre/a")
    wait_for(lambda: len(versions(b, bk)) >= 3 and len(versions(b, "siteb")) == len(versions(a, "siteb")), 90, 2)


def brec(c, bk):
    r = {}
    d = {}
    for kind, v in sorted(versions(c, bk), key=lambda kv: (kv[1]["Key"], kv[1].get("Size", -1), kv[1]["IsLatest"])):
        e = {"kind": kind, "latest": v["IsLatest"]}
        if kind == "v":
            try:
                o = c.get_object(Bucket=bk, Key=v["Key"], VersionId=v["VersionId"])
                body = o["Body"].read()
                e["sha"] = hashlib.sha256(body).hexdigest()[:12]
                h = o["ResponseMetadata"]["HTTPHeaders"]
                e["repl"] = h.get("x-amz-replication-status")
                e["sse"] = h.get("x-amz-server-side-encryption")
            except ClientError as ex:
                e["get"] = err(ex)
        d["%s#%s#%s" % (v["Key"], v.get("Size", "dm"), "L" if v["IsLatest"] else "o")] = e
    r["versions"] = d
    for name, fn in (("tags", lambda: sorted((t["Key"], t["Value"]) for t in c.get_bucket_tagging(Bucket=bk)["TagSet"])),
                     ("policy", lambda: json.loads(c.get_bucket_policy(Bucket=bk)["Policy"])),
                     ("lifecycle", lambda: c.get_bucket_lifecycle_configuration(Bucket=bk)["Rules"]),
                     ("versioning", lambda: c.get_bucket_versioning(Bucket=bk).get("Status")),
                     ("replication", lambda: bool(c.get_bucket_replication(Bucket=bk)["ReplicationConfiguration"]["Rules"]))):
        try:
            r[name] = fn()
        except ClientError as ex:
            r[name] = err(ex)
    return r


def record(s1, s2, out):
    res = {}
    for name, c in (("S1", s1), ("S2", s2)):
        bks = sorted(b["Name"] for b in c.list_buckets()["Buckets"])
        res[name] = {"buckets": bks, "detail": {b: brec(c, b) for b in bks}}
    dump(out, res)


if __name__ == "__main__":
    m = sys.argv[1]
    if m == "seed":
        seed(cl(sys.argv[2]))
    elif m == "ops":
        ops(cl(sys.argv[2]), cl(sys.argv[3]), sys.argv[4])
    elif m == "record":
        record(cl(sys.argv[2]), cl(sys.argv[3]), sys.argv[4])
