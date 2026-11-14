"""Event notification scenario (DOS-83), run inside the s3lite-oracle-py container.
  events.py conf    <ep>                       buckets evb (versioned, all events) and evf (unversioned, prefix/suffix filter) -> queue arn
  events.py spool   <ep>                       a few PUTs/DELETEs while the sink is down (events are spooled in the queue dir)
  events.py ops     <ep>                       the operation set whose events are compared
  events.py collect <sink.jsonl> <out.json>    normalised events (ids and times masked, order independent)
"""
import json
import sys
import time

from botocore.exceptions import ClientError

from fx import cl, dump, err, pattern, put_mp, versions

ARN = "arn:minio:sqs::feat:webhook"
ALL = ["s3:ObjectCreated:*", "s3:ObjectRemoved:*", "s3:ObjectAccessed:*", "s3:ObjectRestore:*", "s3:ObjectTransition:*", "s3:Replication:*",
       "s3:LifecycleExpiration:*", "s3:ObjectTagging:*"]


def conf(c):
    c.create_bucket(Bucket="evb")
    c.put_bucket_versioning(Bucket="evb", VersioningConfiguration={"Status": "Enabled"})
    c.create_bucket(Bucket="evf")
    for ev in (ALL, ["s3:ObjectCreated:*", "s3:ObjectRemoved:*", "s3:ObjectAccessed:*"]):
        try:
            c.put_bucket_notification_configuration(Bucket="evb", NotificationConfiguration={"QueueConfigurations": [{"Id": "all", "QueueArn": ARN, "Events": ev}]})
            print("evb config with", ev)
            break
        except ClientError as e:
            print("evb config failed", err(e), ev)
    c.put_bucket_notification_configuration(Bucket="evf", NotificationConfiguration={"QueueConfigurations": [
        {"Id": "img", "QueueArn": ARN, "Events": ["s3:ObjectCreated:Put", "s3:ObjectRemoved:Delete"],
         "Filter": {"Key": {"FilterRules": [{"Name": "prefix", "Value": "img/"}, {"Name": "suffix", "Value": ".png"}]}}}]})
    print("evb notif:", json.dumps(c.get_bucket_notification_configuration(Bucket="evb").get("QueueConfigurations")))
    print("evf notif:", json.dumps(c.get_bucket_notification_configuration(Bucket="evf").get("QueueConfigurations")))


def spool(c):
    c.put_object(Bucket="evb", Key="spool/a", Body=pattern(100, 1))
    c.put_object(Bucket="evb", Key="spool/b", Body=pattern(200, 2), Metadata={"m": "1"})
    c.delete_object(Bucket="evb", Key="spool/a")
    time.sleep(3)


def ops(c):
    c.put_object(Bucket="evb", Key="k/put", Body=pattern(1000, 3), Metadata={"color": "blue"}, ContentType="text/x-feat")
    c.put_object(Bucket="evb", Key="k/tag", Body=pattern(100, 4), Tagging="a=b")
    c.put_object(Bucket="evb", Key="k/sse", Body=pattern(100, 5), ServerSideEncryption="AES256")
    put_mp(c, "evb", "k/mp", [5 * 1024 * 1024, 1000])
    c.copy_object(Bucket="evb", Key="k/copy", CopySource={"Bucket": "evb", "Key": "k/put"})
    c.copy_object(Bucket="evb", Key="k/copy2", CopySource={"Bucket": "evb", "Key": "k/put"}, MetadataDirective="REPLACE", Metadata={"x": "y"})
    c.get_object(Bucket="evb", Key="k/put")["Body"].read()
    c.get_object(Bucket="evb", Key="k/put", Range="bytes=1-5")["Body"].read()
    c.head_object(Bucket="evb", Key="k/put")
    try:
        c.head_object(Bucket="evb", Key="k/missing")
    except ClientError:
        pass
    c.put_object_tagging(Bucket="evb", Key="k/tag", Tagging={"TagSet": [{"Key": "c", "Value": "d"}]})
    c.get_object_tagging(Bucket="evb", Key="k/tag")
    c.delete_object_tagging(Bucket="evb", Key="k/tag")
    c.delete_object(Bucket="evb", Key="k/put")  # delete marker
    vs = [v for kind, v in versions(c, "evb") if kind == "v" and v["Key"] == "k/tag"]
    c.delete_object(Bucket="evb", Key="k/tag", VersionId=vs[0]["VersionId"])
    dm = [v for kind, v in versions(c, "evb") if kind == "d" and v["Key"] == "k/put"]
    if dm:
        c.delete_object(Bucket="evb", Key="k/put", VersionId=dm[0]["VersionId"])  # removing the marker
    c.delete_object(Bucket="evb", Key="k/never-existed")
    c.delete_objects(Bucket="evb", Delete={"Objects": [{"Key": "k/copy"}, {"Key": "k/copy2"}, {"Key": "k/nothere"}]})
    # filter bucket
    c.put_object(Bucket="evf", Key="img/a.png", Body=b"png")
    c.put_object(Bucket="evf", Key="img/a.txt", Body=b"txt")
    c.put_object(Bucket="evf", Key="doc/b.png", Body=b"png")
    c.get_object(Bucket="evf", Key="img/a.png")["Body"].read()
    c.delete_object(Bucket="evf", Key="img/a.png")
    time.sleep(10)


def norm_event(rec):
    body = rec["body"]
    out = {"path": rec["path"], "auth": bool(rec["auth"]), "ct": rec["ct"], "top": sorted(body.keys()) if isinstance(body, dict) else body}
    if not isinstance(body, dict):
        return out
    out["EventName"] = body.get("EventName")
    out["Key"] = body.get("Key")
    recs = []
    for r in body.get("Records", []):
        r = json.loads(json.dumps(r))
        t = r.get("eventTime", "")
        r["eventTime"] = "ok" if (len(t) >= 24 and t[:2] == "20" and int(t[:4]) >= 2024 and t.endswith("Z")) else "BAD " + t
        ri = r.get("responseElements") or {}
        for k in ("x-amz-request-id", "x-amz-id-2", "x-minio-origin-endpoint"):
            if k in ri:
                ri[k] = "<%s>" % k
        s3 = r.get("s3", {})
        o = s3.get("object", {})
        if "sequencer" in o:
            o["sequencer"] = "<seq>"
        if "versionId" in o:
            o["versionId"] = "<vid>"
        if "userMetadata" in o:
            o["userMetadata"] = dict(sorted(o["userMetadata"].items()))
        rp = r.get("requestParameters") or {}
        for k in ("sourceIPAddress",):
            if k in rp:
                rp[k] = "<ip>"
        src = r.get("source") or {}
        for k in ("host", "port"):
            if k in src:
                src[k] = "<%s>" % k
        if "userAgent" in src:
            src["userAgent"] = src["userAgent"].split("/")[0]
        recs.append(r)
    out["Records"] = recs
    return out


def collect(sink, out):
    evs = []
    try:
        for line in open(sink, encoding="utf-8"):
            evs.append(norm_event(json.loads(line)))
    except FileNotFoundError:
        pass
    evs.sort(key=lambda e: json.dumps(e, sort_keys=True))
    names = {}
    for e in evs:
        names[e.get("EventName")] = names.get(e.get("EventName"), 0) + 1
    dump(out, {"count": len(evs), "by_name": names, "events": evs})


if __name__ == "__main__":
    mode = sys.argv[1]
    if mode == "collect":
        collect(sys.argv[2], sys.argv[3])
    else:
        c = cl(sys.argv[2])
        {"conf": conf, "spool": spool, "ops": ops}[mode](c)
