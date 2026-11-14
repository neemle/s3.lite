"""Bucket replication scenario (DOS-83), run inside the s3lite-oracle-py container.
  repl.py mkbuckets <A-ep> <B-ep>                  buckets on both sides (target-set needs the remote bucket)
  repl.py gen     <A-ep> <B-ep> <arn1> <arn2>        data on A, rule A->B, waits for COMPLETED
  repl.py check   <A-ep> <B-ep> <out.json>           records + mutations (new PUTs, deletes, tagging, copy, reset/resync)
  repl.py offline <A-ep>                             PUTs while the peer is down (shell stops B around this)
  repl.py heal    <A-ep> <B-ep> <out.json>           after B is back: statuses converge (scanner / MRF heal)
"""
import hashlib
import json
import sys

from botocore.exceptions import ClientError

from fx import cl, dump, err, pattern, put_mp, signed, versions, wait_for

PAIRS = [("rsrc", "rdst", ""), ("rsrc2", "rdst2", "rep/")]


def rule_xml(arn, prefix):
    # raw XML: DeleteReplication is a s3.lite extension botocore does not know
    return ("<ReplicationConfiguration><Role>%s</Role><Rule><ID>r-%s</ID><Priority>1</Priority><Status>Enabled</Status>"
            "<DeleteMarkerReplication><Status>Enabled</Status></DeleteMarkerReplication>"
            "<DeleteReplication><Status>Enabled</Status></DeleteReplication>"
            "<Filter><Prefix>%s</Prefix></Filter>"
            "<ExistingObjectReplication><Status>Enabled</Status></ExistingObjectReplication>"
            "<SourceSelectionCriteria><ReplicaModifications><Status>Enabled</Status></ReplicaModifications></SourceSelectionCriteria>"
            "<Destination><Bucket>%s</Bucket></Destination></Rule></ReplicationConfiguration>") % (arn, prefix or "all", prefix, arn)


def mkbuckets(a, b):
    for src, dst, _ in PAIRS:
        a.create_bucket(Bucket=src)
        a.put_bucket_versioning(Bucket=src, VersioningConfiguration={"Status": "Enabled"})
        b.create_bucket(Bucket=dst)
        b.put_bucket_versioning(Bucket=dst, VersioningConfiguration={"Status": "Enabled"})


def gen(a, b, arns):
    # objects that exist before the rule (existing object replication)
    a.put_object(Bucket="rsrc", Key="old/a", Body=pattern(1000, 1))
    a.put_object(Bucket="rsrc", Key="old/b", Body=pattern(200 * 1024, 2), Metadata={"m": "old"})
    for (src, dst, prefix), arn in zip(PAIRS, arns):
        r = signed(a.meta.endpoint_url, "PUT", "/" + src, "replication=", rule_xml(arn, prefix).encode())
        print("put replication", src, r.status_code, r.text[:200])
    a.put_object(Bucket="rsrc", Key="n/plain", Body=pattern(1024, 3), ContentType="text/plain")
    a.put_object(Bucket="rsrc", Key="n/meta", Body=pattern(5000, 4), Metadata={"color": "blue"}, Tagging="k1=v1&k2=v2", CacheControl="max-age=5",
                 ContentType="application/x-feat", ContentDisposition="attachment")
    a.put_object(Bucket="rsrc", Key="n/sse", Body=pattern(100 * 1024, 5), ServerSideEncryption="AES256")
    put_mp(a, "rsrc", "n/mp", [5 * 1024 * 1024, 1024])
    a.put_object(Bucket="rsrc", Key="n/ver", Body=pattern(100, 6))
    a.put_object(Bucket="rsrc", Key="n/ver", Body=pattern(200, 7))
    a.put_object(Bucket="rsrc", Key="n/dm", Body=pattern(100, 8))
    a.delete_object(Bucket="rsrc", Key="n/dm")
    vd = a.put_object(Bucket="rsrc", Key="n/vd", Body=pattern(100, 9))["VersionId"]
    a.put_object(Bucket="rsrc", Key="n/vd", Body=pattern(101, 9))
    a.delete_object(Bucket="rsrc", Key="n/vd", VersionId=vd)
    a.put_object(Bucket="rsrc", Key="skip", Body=b"x")  # rsrc rule covers everything
    a.put_object(Bucket="rsrc2", Key="rep/in", Body=pattern(300, 1))
    a.put_object(Bucket="rsrc2", Key="norep/out", Body=pattern(300, 2))
    # existing objects: resync
    for arn in arns[:1]:
        r = signed(a.meta.endpoint_url, "PUT", "/rsrc", "replication-reset&older-than=0s&arn=" + arn.replace(":", "%3A").replace("/", "%2F"))
        print("reset", r.status_code, r.text[:200])
    ok = wait_for(lambda: converged(a, b, ["rsrc", "rsrc2"]), 180, 2)
    print("converged:", bool(ok))
    sys.exit(0 if ok else 1)


def status_of(a, bkt, k, vid):
    try:
        h = a.head_object(Bucket=bkt, Key=k, VersionId=vid)["ResponseMetadata"]["HTTPHeaders"]
        return h.get("x-amz-replication-status", "")
    except ClientError as e:
        return err(e)


def converged(a, b, buckets):
    for src in buckets:
        for kind, v in versions(a, src):
            if kind == "v" and v["Key"] != "norep/out" and status_of(a, src, v["Key"], v["VersionId"]) not in ("COMPLETED", ""):
                return False
    dstmap = {"rsrc": "rdst", "rsrc2": "rdst2"}
    for src in buckets:
        av = {(v["Key"], v["VersionId"]) for kind, v in versions(a, src) if kind == "v" and v["Key"] != "norep/out"}
        bv = {(v["Key"], v["VersionId"]) for kind, v in versions(b, dstmap[src]) if kind == "v"}
        if av != bv:
            return False
    return True


def vrec(c, bkt, k, vid):
    r = {}
    try:
        o = c.get_object(Bucket=bkt, Key=k, VersionId=vid)
        body = o["Body"].read()
        h = o["ResponseMetadata"]["HTTPHeaders"]
        r["get"] = {"len": len(body), "sha": hashlib.sha256(body).hexdigest()[:12]}
        r["head"] = {x: h.get(x) for x in ("etag", "content-type", "cache-control", "content-disposition", "x-amz-replication-status", "x-amz-meta-color",
                                           "x-amz-meta-m", "x-amz-server-side-encryption", "x-amz-tagging-count", "x-amz-mp-parts-count",
                                           "x-amz-storage-class", "x-amz-object-lock-mode") if h.get(x) is not None}
    except ClientError as e:
        r["get"] = err(e)
    try:
        r["tags"] = {t["Key"]: t["Value"] for t in c.get_object_tagging(Bucket=bkt, Key=k, VersionId=vid)["TagSet"]}
    except ClientError as e:
        r["tags"] = err(e)
    return r


def snapshot(a, b):
    s = {}
    for side, c, buckets in (("A", a, ["rsrc", "rsrc2"]), ("B", b, ["rdst", "rdst2"])):
        for bkt in buckets:
            d = {}
            for kind, v in sorted(versions(c, bkt), key=lambda kv: (kv[1]["Key"], kv[1].get("Size", -1), kv[1].get("ETag", ""), kv[1]["IsLatest"])):
                name = "%s#%s#%s" % (v["Key"], v.get("Size", "dm"), "L" if v["IsLatest"] else "o")
                e = {"kind": kind, "latest": v["IsLatest"]}
                if kind == "v":
                    e.update(vrec(c, bkt, v["Key"], v["VersionId"]))
                d[name] = e
            s[side + ":" + bkt] = d
    # the version ids of A are kept on B
    s["same_version_ids"] = {
        "rsrc": sorted((v["Key"], v["VersionId"]) for k, v in versions(a, "rsrc") if k == "v") == sorted((v["Key"], v["VersionId"]) for k, v in versions(b, "rdst") if k == "v")}
    return s


def metrics(a, bkt):
    out = {}
    for q in ("replication-metrics", "replication-metrics=2"):
        r = signed(a.meta.endpoint_url, "GET", "/" + bkt, q)
        try:
            j = r.json()
        except Exception:
            j = r.text[:200]
        out[q] = (r.status_code, scrub_metrics(j))
    return out


KEEP = {"completedReplicationSize", "failedReplicationCount", "pendingReplicationCount", "pendingReplicationSize", "replicaSize", "replicationCount",
        "replicaCount", "ReplicaSize", "ReplicaCount", "Uptime", "count", "bytes", "totals", "failed", "failedCount", "failedSize"}


def scrub_metrics(j, top=True):
    """keep the counters (stable) and the key sets of the rest"""
    if isinstance(j, dict):
        out = {}
        for k, v in j.items():
            if isinstance(v, (int, float)) and not isinstance(v, bool):
                out[k] = v if (k in KEEP) else "<num>"
            elif isinstance(v, dict) and k in ("replicationLatency", "queued", "qStats", "currStats", "avg", "curr", "max", "lastMinute", "lastHour", "failed"):
                out[k] = sorted(v.keys())
            else:
                out[k] = scrub_metrics(v, False)
        return out
    if isinstance(j, list):
        return [scrub_metrics(x, False) for x in j]
    return j


def check(a, b, out):
    ep = a.meta.endpoint_url
    res = {"start": snapshot(a, b)}
    res["config"] = a.get_bucket_replication(Bucket="rsrc")["ReplicationConfiguration"]
    res["config2"] = a.get_bucket_replication(Bucket="rsrc2")["ReplicationConfiguration"]
    res["metrics_start"] = metrics(a, "rsrc")
    r = signed(ep, "GET", "/rsrc", "replication-reset-status")
    res["reset_status_start"] = (r.status_code, r.text[:300])
    r = signed(ep, "GET", "/rsrc", "replication-check")
    res["repl_check"] = (r.status_code, r.text[:300])
    # ---- new work on this side
    a.put_object(Bucket="rsrc", Key="m/plain", Body=pattern(2048, 21))
    a.put_object(Bucket="rsrc", Key="m/meta", Body=pattern(5000, 22), Metadata={"color": "red"}, Tagging="a=1", ContentType="application/x-m")
    a.put_object(Bucket="rsrc", Key="m/sse", Body=pattern(100 * 1024, 23), ServerSideEncryption="AES256")
    put_mp(a, "rsrc", "m/mp", [5 * 1024 * 1024, 4096])
    a.put_object(Bucket="rsrc", Key="m/ver", Body=pattern(10, 24))
    a.put_object(Bucket="rsrc", Key="m/ver", Body=pattern(11, 25))
    a.put_object(Bucket="rsrc", Key="m/dm", Body=pattern(10, 26))
    wait_for(lambda: status_of(a, "rsrc", "m/dm", a.head_object(Bucket="rsrc", Key="m/dm")["VersionId"]) == "COMPLETED", 60, 0.2)
    a.delete_object(Bucket="rsrc", Key="m/dm")
    # the delete marker replicates through the delete path (not counted as data replication); when the scanner finds it still
    # PENDING it heals it as HealReplicationType, which IS counted (size 0): wait for B so the counters do not depend on that race
    wait_for(lambda: any(k == "d" and v["Key"] == "m/dm" for k, v in versions(b, "rdst")), 60, 0.2)
    vd = a.put_object(Bucket="rsrc", Key="m/vd", Body=pattern(12, 27))["VersionId"]
    # the version is deleted below: let it replicate first, otherwise whether it is counted (12 bytes, completed) depends on
    # the race between the replication worker and the delete (Go and Rust differ by one object in the counters otherwise)
    wait_for(lambda: status_of(a, "rsrc", "m/vd", vd) == "COMPLETED", 60, 0.2)
    a.put_object(Bucket="rsrc", Key="m/vd", Body=pattern(13, 27))
    a.delete_object(Bucket="rsrc", Key="m/vd", VersionId=vd)
    wait_for(lambda: not any(v["Key"] == "m/vd" and v["VersionId"] == vd for k, v in versions(b, "rdst")), 60, 0.2)
    a.copy_object(Bucket="rsrc", Key="m/copy", CopySource={"Bucket": "rsrc", "Key": "n/meta"})
    a.put_object(Bucket="rsrc2", Key="rep/m", Body=pattern(77, 28))
    wait_for(lambda: converged(a, b, ["rsrc", "rsrc2"]), 120, 2)
    # metadata-only changes replicate as metadata (tagging)
    tagkeys = []
    for k, t in (("n/plain", {"Key": "t", "Value": "1"}), ("n/meta", {"Key": "t2", "Value": "2"})):
        try:
            a.put_object_tagging(Bucket="rsrc", Key=k, Tagging={"TagSet": [t]})
            tagkeys.append(k)
        except ClientError as e:  # the key is gone when the check runs on a volume an earlier run already worked on
            res["tag_" + k] = err(e)
    wait_for(lambda: all(tags_equal(a, b, k) for k in tagkeys), 60, 2)
    res["tags_replicated"] = {k: tags_equal(a, b, k) for k in tagkeys}
    res["metrics_mid"] = metrics(a, "rsrc")  # before the resync: the counters of the new work alone
    # resync of everything (existing object replication, new reset id)
    arn = a.get_bucket_replication(Bucket="rsrc")["ReplicationConfiguration"]["Role"]
    r = signed(ep, "PUT", "/rsrc", "replication-reset&older-than=0s&arn=" + arn.replace(":", "%3A").replace("/", "%2F"))
    res["reset_status_code"] = r.status_code
    try:
        res["reset_body_keys"] = sorted(r.json().keys())
    except Exception:
        res["reset_body"] = r.text[:200]
    wait_for(lambda: converged(a, b, ["rsrc", "rsrc2"]), 120, 2)
    r = signed(ep, "GET", "/rsrc", "replication-reset-status")
    try:
        j = r.json()
        res["reset_status_end"] = (r.status_code, sorted(j.keys()), [sorted(t.keys()) for t in (j.get("Targets") or [])])
    except Exception:
        res["reset_status_end"] = (r.status_code, r.text[:200])
    res["converged"] = bool(converged(a, b, ["rsrc", "rsrc2"]))
    res["end"] = snapshot(a, b)
    res["metrics_end"] = metrics(a, "rsrc")
    dump(out, res)


def tags_equal(a, b, k):
    ta = a.get_object_tagging(Bucket="rsrc", Key=k)["TagSet"]
    tb = b.get_object_tagging(Bucket="rdst", Key=k)["TagSet"]
    return sorted(map(str, ta)) == sorted(map(str, tb)) and len(ta) > 0


def offline(a):
    a.put_object(Bucket="rsrc", Key="off/1", Body=pattern(500, 31))
    a.put_object(Bucket="rsrc", Key="off/2", Body=pattern(200 * 1024, 32), Metadata={"x": "y"})
    a.delete_object(Bucket="rsrc", Key="n/plain")
    wait_for(lambda: False, 12)
    r = {}
    for k in ("off/1", "off/2"):
        r[k] = a.head_object(Bucket="rsrc", Key=k)["ResponseMetadata"]["HTTPHeaders"].get("x-amz-replication-status")
    print("offline statuses", r)


def heal(a, b, out):
    ok = wait_for(lambda: converged(a, b, ["rsrc", "rsrc2"]), 240, 3)
    res = {"converged_after_heal": bool(ok), "snap": snapshot(a, b)}
    dump(out, res)


if __name__ == "__main__":
    mode = sys.argv[1]
    a, b = cl(sys.argv[2]), cl(sys.argv[3]) if mode != "offline" else None
    if mode == "mkbuckets":
        mkbuckets(a, b)
    elif mode == "gen":
        gen(a, b, sys.argv[4:6])
    elif mode == "check":
        check(a, b, sys.argv[4])
    elif mode == "offline":
        offline(a)
    elif mode == "heal":
        heal(a, b, sys.argv[4])
