"""Site replication scenario (DOS-83), run inside the s3lite-oracle-py container.
  site.py seed   <S1-ep>                    pre-existing bucket/objects on S1 (before sr-add)
  site.py ops    <A-ep> <B-ep> <tag>        changes made on A (buckets, objects, bucket config); waits until B has them
  site.py record <S1-ep> <S2-ep> <out.json> state of both sites (buckets, versions, policies, tags, lifecycle)
  site.py peermeta <ep> <out.json>          every SRBucketMeta type sent straight to PUT site-replication/peer/bucket-meta (as a peer
                                            would): the answers and the resulting bucket configuration, compared between Go and Rust
"""
import base64
import datetime
import hashlib
import json
import sys
import time

from botocore.exceptions import ClientError

from fx import cl, dump, err, pattern, put_mp, signed, versions, wait_for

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
    # the other SRBucketMeta types: SSE config, CORS, quota (admin API), object lock (bucket created with lock enabled)
    a.put_bucket_encryption(Bucket=bk, ServerSideEncryptionConfiguration={"Rules": [{"ApplyServerSideEncryptionByDefault": {"SSEAlgorithm": "AES256"}}]})
    a.put_bucket_cors(Bucket=bk, CORSConfiguration={"CORSRules": [{"AllowedMethods": ["GET", "PUT"], "AllowedOrigins": ["https://app.example"], "AllowedHeaders": ["*"]}]})
    r = signed(a.meta.endpoint_url, "PUT", "/minio/admin/v3/set-bucket-quota", "bucket=" + bk, json.dumps({"quota": 10485760, "quotatype": "hard"}).encode())
    print("set quota", bk, r.status_code, r.text[:100])
    lk = "sitelock-" + tag
    a.create_bucket(Bucket=lk, ObjectLockEnabledForBucket=True)
    a.put_object_lock_configuration(Bucket=lk, ObjectLockConfiguration={"ObjectLockEnabled": "Enabled", "Rule": {"DefaultRetention": {"Mode": "GOVERNANCE", "Days": 1}}})
    wait_for(lambda: bk in [x["Name"] for x in b.list_buckets()["Buckets"]], 60, 2)
    wait_for(lambda: lk in [x["Name"] for x in b.list_buckets()["Buckets"]], 60, 2)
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
                     ("encryption", lambda: c.get_bucket_encryption(Bucket=bk)["ServerSideEncryptionConfiguration"]["Rules"]),
                     ("cors", lambda: c.get_bucket_cors(Bucket=bk)["CORSRules"]),
                     ("objectlock", lambda: c.get_object_lock_configuration(Bucket=bk)["ObjectLockConfiguration"]),
                     ("quota", lambda: json.loads(signed(c.meta.endpoint_url, "GET", "/minio/admin/v3/get-bucket-quota", "bucket=" + bk).text)),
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


NS = "http://s3.amazonaws.com/doc/2006-03-01/"


def b64(x):
    return base64.b64encode(x.encode()).decode()


def peermeta(c, out):
    """SRBucketMeta items applied to a server that is not (yet) part of a site replication: same answers and effect on Go and Rust"""
    ep = c.meta.endpoint_url
    res = {"calls": {}, "state": {}}
    c.create_bucket(Bucket="pm1")
    c.create_bucket(Bucket="pm2", ObjectLockEnabledForBucket=True)
    t0 = datetime.datetime.now(datetime.timezone.utc)

    def stamp(sec):
        return (t0 + datetime.timedelta(seconds=sec)).strftime("%Y-%m-%dT%H:%M:%S.%fZ")

    def send(name, item):
        r = signed(ep, "PUT", "/minio/admin/v3/site-replication/peer/bucket-meta", "api-version=1", json.dumps(item).encode())
        try:
            body = r.json()
            body = {"Code": body.get("Code"), "Message": body.get("Message")}
        except Exception:
            body = r.text[:100]
        res["calls"][name] = [r.status_code, body]

    def snap(key):
        res[key] = {}
        for bk in ("pm1", "pm2"):
            r = {}
            for name, fn in (("tags", lambda: sorted((t["Key"], t["Value"]) for t in c.get_bucket_tagging(Bucket=bk)["TagSet"])),
                             ("policy", lambda: json.loads(c.get_bucket_policy(Bucket=bk)["Policy"])),
                             ("lifecycle", lambda: c.get_bucket_lifecycle_configuration(Bucket=bk)["Rules"]),
                             ("versioning", lambda: c.get_bucket_versioning(Bucket=bk).get("Status")),
                             ("encryption", lambda: c.get_bucket_encryption(Bucket=bk)["ServerSideEncryptionConfiguration"]["Rules"]),
                             ("cors", lambda: c.get_bucket_cors(Bucket=bk)["CORSRules"]),
                             ("objectlock", lambda: c.get_object_lock_configuration(Bucket=bk)["ObjectLockConfiguration"]),
                             ("quota", lambda: json.loads(signed(ep, "GET", "/minio/admin/v3/get-bucket-quota", "bucket=" + bk).text))):
                try:
                    r[name] = fn()
                except ClientError as ex:
                    r[name] = err(ex)
            res[key][bk] = r

    pol = {"Version": "2012-10-17", "Statement": [{"Effect": "Allow", "Principal": {"AWS": ["*"]}, "Action": ["s3:GetObject"], "Resource": ["arn:aws:s3:::pm1/*"]}]}
    send("versioning", {"type": "version-config", "bucket": "pm1", "versioningConfig": b64('<VersioningConfiguration xmlns="%s"><Status>Enabled</Status></VersioningConfiguration>' % NS), "updatedAt": stamp(1)})
    send("tags", {"type": "tags", "bucket": "pm1", "tags": b64("<Tagging><TagSet><Tag><Key>k</Key><Value>v</Value></Tag></TagSet></Tagging>"), "updatedAt": stamp(2)})
    send("policy", {"type": "policy", "bucket": "pm1", "policy": pol, "updatedAt": stamp(3)})
    send("lock", {"type": "object-lock-config", "bucket": "pm2", "objectLockConfig": b64(
        '<ObjectLockConfiguration xmlns="%s"><ObjectLockEnabled>Enabled</ObjectLockEnabled><Rule><DefaultRetention><Mode>GOVERNANCE</Mode><Days>1</Days></DefaultRetention></Rule></ObjectLockConfiguration>' % NS), "updatedAt": stamp(4)})
    send("sse", {"type": "sse-config", "bucket": "pm1", "sseConfig": b64(
        '<ServerSideEncryptionConfiguration xmlns="%s"><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>AES256</SSEAlgorithm></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>' % NS), "updatedAt": stamp(5)})
    send("quota", {"type": "quota-config", "bucket": "pm1", "quota": {"quota": 1048576, "quotatype": "hard"}, "updatedAt": stamp(6)})
    send("cors", {"type": "cors-config", "bucket": "pm1", "cors": b64(
        '<CORSConfiguration xmlns="%s"><CORSRule><AllowedMethod>GET</AllowedMethod><AllowedOrigin>https://a.example</AllowedOrigin></CORSRule></CORSConfiguration>' % NS), "updatedAt": stamp(7)})
    send("lc", {"type": "lc-config", "bucket": "pm1", "expLCConfig": b64(
        '<LifecycleConfiguration><Rule><ID>exp</ID><Status>Enabled</Status><Filter><Prefix>tmp/</Prefix></Filter><Expiration><Days>30</Days></Expiration></Rule></LifecycleConfiguration>'), "updatedAt": stamp(8)})
    send("bulk", {"type": "", "bucket": "pm2", "policy": json.loads(json.dumps(pol).replace("pm1", "pm2")), "versioningConfig": b64(
        '<VersioningConfiguration xmlns="%s"><Status>Enabled</Status></VersioningConfiguration>' % NS), "updatedAt": stamp(9)})
    # an update older than the stored one is ignored; null deletes
    snap("state_applied")
    send("policy_old", {"type": "policy", "bucket": "pm1", "policy": None, "updatedAt": stamp(-100)})
    send("tags_old", {"type": "tags", "bucket": "pm1", "tags": b64("<Tagging><TagSet></TagSet></Tagging>"), "updatedAt": stamp(-100)})
    send("unknown_bucket", {"type": "tags", "bucket": "nope", "tags": b64("<Tagging><TagSet></TagSet></Tagging>"), "updatedAt": stamp(10)})
    send("no_bucket", {"type": "tags", "bucket": "", "updatedAt": stamp(10)})
    send("policy_null", {"type": "policy", "bucket": "pm1", "policy": None, "updatedAt": stamp(11)})
    send("lc_delete", {"type": "lc-config", "bucket": "pm1", "updatedAt": stamp(12)})
    send("tags_delete", {"type": "tags", "bucket": "pm1", "updatedAt": stamp(13)})
    send("quota_delete", {"type": "quota-config", "bucket": "pm1", "updatedAt": stamp(14)})
    snap("state")
    dump(out, res)


if __name__ == "__main__":
    m = sys.argv[1]
    if m == "seed":
        seed(cl(sys.argv[2]))
    elif m == "ops":
        ops(cl(sys.argv[2]), cl(sys.argv[3]), sys.argv[4])
    elif m == "record":
        record(cl(sys.argv[2]), cl(sys.argv[3]), sys.argv[4])
    elif m == "peermeta":
        peermeta(cl(sys.argv[2]), sys.argv[3])
