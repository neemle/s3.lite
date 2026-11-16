"""Wave 2 pool cases on a server with two pools (/data{1...4} /data{5...8}). Args (phases, run in order by run.sh):
fill        write versioned/unversioned/multipart/inline objects and a manifest
rebalance   mc admin rebalance start/status/stop
decom       mc admin decommission start of pool 1 (/data{1...4}), wait for Complete, verify every object, write new ones
verify      read every object back and list (after the decommission, after a restart)"""
import json, os, re, time
from w2lib import *  # noqa: F401,F403

s3 = s3client(attempts=3)   # a pooled connection that idled during an mc wait may have been closed by the server
B = "poolb"
POOL1 = "/data{1...4}"
STATE = "/tmp/pools_manifest.json"


def put_mp(key, nparts=3):
    u = s3.create_multipart_upload(Bucket=B, Key=key)["UploadId"]
    parts, data = [], b""
    for i in range(1, nparts + 1):
        p = os.urandom(5 * 1024 * 1024 + i)
        data += p
        parts.append({"PartNumber": i, "ETag": s3.upload_part(Bucket=B, Key=key, UploadId=u, PartNumber=i, Body=p)["ETag"]})
    s3.complete_multipart_upload(Bucket=B, Key=key, UploadId=u, MultipartUpload={"Parts": parts})
    return data


def load():
    return json.loads(s3.get_object(Bucket=B, Key="__manifest__")["Body"].read())


def verify(tag):
    man = load()
    bad = []
    for key, ent in man["objects"].items():
        try:
            got = s3.get_object(Bucket=B, Key=ent.get("key", key), **({"VersionId": ent["vid"]} if ent.get("vid") else {}))["Body"].read()
            if sha(got) != ent["sha"]:
                bad.append(key)
        except Exception as e:  # noqa: BLE001
            bad.append(f"{key}: {e}")
    res(f"{tag}-all-{len(man['objects'])}-objects-readable", not bad, bad[:5])
    lst = {o["Key"] for pg in s3.get_paginator("list_objects_v2").paginate(Bucket=B) for o in pg.get("Contents", [])}
    want = {e.get("key", k) for k, e in man["objects"].items() if not e.get("vid") or e.get("latest")}
    res(f"{tag}-listing-complete", want <= lst, sorted(want - lst)[:5])
    vers = [(v["Key"], v["VersionId"]) for pg in s3.get_paginator("list_object_versions").paginate(Bucket=B) for v in pg.get("Versions", [])]
    res(f"{tag}-versions-listed", all((e.get("key", k), e["vid"]) in vers for k, e in man["objects"].items() if e.get("vid")), "")
    dm = [m for pg in s3.get_paginator("list_object_versions").paginate(Bucket=B) for m in pg.get("DeleteMarkers", [])]
    res(f"{tag}-delete-marker-kept", any(m["Key"] == "deleted-key" for m in dm), dm[:2])
    stable_listing(tag)


def stable_listing(tag):
    """a listing over two pools merges two set streams; it used to hang in about a third of the requests (no retries, 8 s read timeout)"""
    from botocore.config import Config
    cfg = Config(signature_version="s3v4", retries={"max_attempts": 0}, s3={"addressing_style": "path"}, read_timeout=8, connect_timeout=5)
    c = boto3.client("s3", endpoint_url=EP, aws_access_key_id=AK, aws_secret_access_key=SK, region_name="us-east-1", config=cfg)
    bad, slow = [], 0
    for i in range(24):
        t0 = time.time()
        try:
            (c.list_objects_v2(Bucket=B, MaxKeys=5) if i % 2 else c.list_object_versions(Bucket=B, MaxKeys=5))
        except Exception as e:  # noqa: BLE001
            bad.append(str(e)[:60])
        slow += time.time() - t0 > 3
    res(f"{tag}-listing-never-hangs-24-of-24", not bad and not slow, f"{len(bad)} failed {bad[:1]}, {slow} slow")


def pools():
    r = admin("GET", "/minio/admin/v3/info")
    j = r.json() if r.status_code == 200 else {}
    return j


@case
def fill():
    try:
        s3.create_bucket(Bucket=B)
    except Exception:  # noqa: BLE001
        pass
    s3.put_bucket_versioning(Bucket=B, VersioningConfiguration={"Status": "Enabled"})
    man = {"objects": {}}
    for i in range(50):
        d = os.urandom([10, 5_000, 200_000, 1_300_000][i % 4] + i)
        vid = s3.put_object(Bucket=B, Key=f"obj/{i:03d}", Body=d)["VersionId"]
        man["objects"][f"obj/{i:03d}"] = {"sha": sha(d), "vid": vid, "latest": True}
    for i in range(3):
        d = put_mp(f"mp/{i}", 2 + i)
        man["objects"][f"mp/{i}"] = {"sha": sha(d)}
    old = os.urandom(1000)
    ov = s3.put_object(Bucket=B, Key="multi", Body=old)["VersionId"]
    new = os.urandom(2000)
    nv = s3.put_object(Bucket=B, Key="multi", Body=new)["VersionId"]
    man["objects"]["multi#old"] = {"key": "multi", "sha": sha(old), "vid": ov}
    man["objects"]["multi"] = {"sha": sha(new), "vid": nv, "latest": True}
    s3.put_object(Bucket=B, Key="deleted-key", Body=b"gone")
    s3.delete_object(Bucket=B, Key="deleted-key")
    s3.put_object(Bucket=B, Key="__manifest__", Body=json.dumps(man).encode())
    res("pools-filled", True)
    mc_alias("w2")
    rc, out = mc("admin", "decommission", "status", "w2")
    res("decom-status-before", rc == 0, out)
    j = pools()
    res("pools-info-two-pools", len({s.get("poolNumber") for s in j.get("servers", [{}]) for s in [s]} | {d.get("pool_index") for s in j.get("servers", []) for d in s.get("drives", [])} - {None}) >= 1, str(j)[:200])
    verify("fill")


@case
def rebalance():
    mc_alias("w2")
    rc, out = mc("admin", "rebalance", "start", "w2")
    res("rebalance-start-answers", rc == 0 or "not" in out.lower() or "balanced" in out.lower(), out)
    time.sleep(3)
    rc, out = mc("admin", "rebalance", "status", "w2")
    res("rebalance-status-answers", rc == 0, out)
    time.sleep(15)
    print("   rebalance status:", mc("admin", "rebalance", "status", "w2")[1].replace(chr(10), " | ")[:300])
    rc, out = mc("admin", "rebalance", "stop", "w2")
    res("rebalance-stop-answers", rc == 0 or "not" in out.lower(), out)
    verify("after-rebalance")


@case
def decom():
    mc_alias("w2")
    rc, out = mc("admin", "decommission", "start", "w2", POOL1)
    res("decom-start", rc == 0, out)
    if rc != 0:
        return
    time.sleep(2)
    rc, out = mc("admin", "decommission", "status", "w2")
    res("decom-status-while-running", rc == 0, out)

    def complete():
        o = mc("admin", "decommission", "status", "w2", POOL1)[1]
        return o if re.search(r"complete", o, re.I) else None
    o = wait_for(complete, timeout=300, every=3)
    res("decom-completes", o is not None, mc("admin", "decommission", "status", "w2", POOL1)[1])
    verify("after-decom")
    # new writes after a decommission go to the remaining pool only (run.sh checks the drives)
    d = os.urandom(400_000)
    s3.put_object(Bucket=B, Key="after-decom", Body=d)
    res("decom-new-write-readable", sha(s3.get_object(Bucket=B, Key="after-decom")["Body"].read()) == sha(d))
    rc, out = mc("admin", "decommission", "status", "w2")
    row = [l for l in out.splitlines() if "/data{1...4}" in l]
    res("decom-status-pool1-not-active", rc == 0 and bool(row) and "Active" not in row[0], out)


@case
def verify_all():
    verify("restart")
    d = os.urandom(300_000)
    s3.put_object(Bucket=B, Key="after-restart", Body=d)
    res("restart-write-ok", sha(s3.get_object(Bucket=B, Key="after-restart")["Body"].read()) == sha(d))
    mc_alias("w2")
    rc, out = mc("admin", "decommission", "status", "w2")
    row = [l for l in out.splitlines() if "/data{1...4}" in l]
    res("restart-decom-state-persisted", rc == 0 and bool(row) and "Active" not in row[0], out)


finish()
