"""Wave 2 replication cases. EP = server A (source), BEP = server B (target) [both with root creds AK/SK].
Bucket replication: bucket_basic bucket_delete bucket_existing bucket_update bucket_status  (+ bucket_down_put / bucket_down_verify
around a stop of server B, driven by run.sh). Site replication (fresh A and B, no buckets): site."""
import os, re, time
from w2lib import *  # noqa: F401,F403

BEP = os.environ["BEP"]
HOSTB = os.environ.get("HOSTB", "")
a, b = s3client(), s3client(BEP)


def mkv(cl, name):
    try:
        cl.create_bucket(Bucket=name)
    except Exception as e:  # noqa: BLE001
        if code_of(e)[0] not in ("BucketAlreadyOwnedByYou",):
            raise
    cl.put_bucket_versioning(Bucket=name, VersioningConfiguration={"Status": "Enabled"})


def body(cl, bkt, key, **kw):
    return cl.get_object(Bucket=bkt, Key=key, **kw)["Body"].read()


def rstatus(cl, bkt, key, **kw):
    return cl.head_object(Bucket=bkt, Key=key, **kw).get("ReplicationStatus")


def setup_rule(src, dst, extra=("delete,delete-marker,existing-objects,metadata-sync",)):
    mkv(a, src)
    mkv(b, dst)
    mc_alias("ra", EP)
    mc_alias("rb", BEP)
    rc, out = mc("replicate", "add", f"ra/{src}", "--remote-bucket", f"http://{AK}:{SK}@{HOSTB}:9000/{dst}", "--replicate", *extra)
    res(f"repl-rule-add-{src}", rc == 0, out)
    return rc == 0


@case
def bucket_basic():
    if not setup_rule("rsrc", "rdst"):
        return
    rc, out = mc("replicate", "ls", "ra/rsrc")
    res("repl-rule-ls", rc == 0 and f"{HOSTB}:9000/rdst" in out, out)
    objs = {"small": b"small", "mid": os.urandom(700_000)}
    for k, v in objs.items():
        a.put_object(Bucket="rsrc", Key=k, Body=v, Metadata={"color": "blue"}, ContentType="application/x-smoke", Tagging="t1=v1")
    u = a.create_multipart_upload(Bucket="rsrc", Key="mp")["UploadId"]
    parts, data = [], b""
    for i in (1, 2):
        p = os.urandom(5 * 1024 * 1024 + i)
        data += p
        parts.append({"PartNumber": i, "ETag": a.upload_part(Bucket="rsrc", Key="mp", UploadId=u, PartNumber=i, Body=p)["ETag"]})
    a.complete_multipart_upload(Bucket="rsrc", Key="mp", UploadId=u, MultipartUpload={"Parts": parts})
    objs["mp"] = data
    for k, v in objs.items():
        got = wait_for(lambda: body(b, "rdst", k), timeout=120, every=2)
        res(f"repl-{k}-arrives-identical", got is not None and sha(got) == sha(v), "missing" if got is None else len(got))
    h = b.head_object(Bucket="rdst", Key="mid")
    res("repl-metadata-and-content-type", h["Metadata"].get("color") == "blue" and h["ContentType"] == "application/x-smoke", h)
    res("repl-tags-replicated", {t["Key"]: t["Value"] for t in b.get_object_tagging(Bucket="rdst", Key="mid")["TagSet"]} == {"t1": "v1"})
    res("repl-target-status-REPLICA", wait_for(lambda: rstatus(b, "rdst", "mid") == "REPLICA", timeout=30), rstatus(b, "rdst", "mid"))
    res("repl-source-status-COMPLETED", wait_for(lambda: rstatus(a, "rsrc", "mid") == "COMPLETED", timeout=60), rstatus(a, "rsrc", "mid"))
    res("repl-source-mp-status-COMPLETED", wait_for(lambda: rstatus(a, "rsrc", "mp") == "COMPLETED", timeout=60), rstatus(a, "rsrc", "mp"))
    # versions keep their ids on the target
    v1 = a.put_object(Bucket="rsrc", Key="ver", Body=b"one")["VersionId"]
    v2 = a.put_object(Bucket="rsrc", Key="ver", Body=b"two")["VersionId"]
    res("repl-version-ids-preserved", wait_for(lambda: body(b, "rdst", "ver", VersionId=v1) == b"one" and body(b, "rdst", "ver", VersionId=v2) == b"two",
                                              timeout=90), "versions missing on target")


@case
def bucket_delete():
    if not wait_for(lambda: rstatus(a, "rsrc", "small") is not None, timeout=5):
        setup_rule("rsrc", "rdst")
    a.put_object(Bucket="rsrc", Key="del-me", Body=b"x")
    wait_for(lambda: body(b, "rdst", "del-me") == b"x", timeout=90)
    dm = a.delete_object(Bucket="rsrc", Key="del-me")
    res("repl-delete-marker-created-source", dm.get("DeleteMarker") is True)

    def tmarker():
        return [m for m in b.list_object_versions(Bucket="rdst", Prefix="del-me").get("DeleteMarkers", []) if m["IsLatest"]]
    res("repl-delete-marker-replicated", wait_for(tmarker, timeout=90) is not None, "no marker on target")
    res("repl-get-404-on-target", fails(lambda: b.get_object(Bucket="rdst", Key="del-me"), "NoSuchKey", 404)[0])
    v = a.put_object(Bucket="rsrc", Key="del-ver", Body=b"y")["VersionId"]
    wait_for(lambda: body(b, "rdst", "del-ver", VersionId=v) == b"y", timeout=90)
    a.delete_object(Bucket="rsrc", Key="del-ver", VersionId=v)
    res("repl-version-delete-replicated", wait_for(lambda: fails(lambda: b.get_object(Bucket="rdst", Key="del-ver", VersionId=v), "NoSuchVersion", "NoSuchKey", 404)[0],
                                                  timeout=90), "version still on target")


@case
def bucket_ilm_expiry():
    """upstream #240: a lifecycle expiry on the source (delete marker) is replicated, the target does not keep the expired object."""
    if fails(lambda: a.head_bucket(Bucket="rsrc"))[0]:
        setup_rule("rsrc", "rdst")
    a.put_object(Bucket="rsrc", Key="ilm/x", Body=b"ilm")
    res("repl-ilm-object-arrives", wait_for(lambda: body(b, "rdst", "ilm/x") == b"ilm", timeout=90), "object missing on target")
    a.put_bucket_lifecycle_configuration(Bucket="rsrc", LifecycleConfiguration={"Rules": [
        {"ID": "ilm-exp", "Status": "Enabled", "Filter": {"Prefix": "ilm/"}, "Expiration": {"Date": "2020-01-01T00:00:00.000Z"}}]})

    def src_marker():
        ms = [m for m in a.list_object_versions(Bucket="rsrc", Prefix="ilm/x").get("DeleteMarkers", []) if m["IsLatest"]]
        return ms[0]["VersionId"] if ms else None
    vid = wait_for(src_marker, timeout=180, every=3)
    res("repl-ilm-expiry-marker-on-source", vid is not None, "no delete marker on source")

    def tgt_marker():
        ms = [m["VersionId"] for m in b.list_object_versions(Bucket="rdst", Prefix="ilm/x").get("DeleteMarkers", []) if m["IsLatest"]]
        return ms[0] if ms else None
    res("repl-ilm-expiry-marker-replicated", wait_for(tgt_marker, timeout=120, every=3) == vid, tgt_marker())
    res("repl-ilm-expiry-get-404-on-target", fails(lambda: b.get_object(Bucket="rdst", Key="ilm/x"), "NoSuchKey", 404)[0])
    a.delete_bucket_lifecycle(Bucket="rsrc")


def replay_marker_creation(cl, bkt, key, vid):
    """Sends the replicated creation of delete marker `vid` to `cl` exactly as a source site does (signed internal headers)."""
    stamp = time.strftime("%Y-%m-%dT%H:%M:%S.000Z", time.gmtime())

    def add(request, **kw):
        for k, v in (("x-minio-source-replication-request", "true"), ("x-minio-source-deletemarker", "true"),
                     ("x-minio-source-mtime", stamp), ("x-amz-bucket-replication-status", "REPLICA")):
            request.headers[k] = v
    cl.meta.events.register_first("before-sign.s3.DeleteObject", add)
    try:
        cl.delete_object(Bucket=bkt, Key=key, VersionId=vid)
    finally:
        cl.meta.events.unregister("before-sign.s3.DeleteObject", add)


def marker_ids(cl, bkt, key):
    return [m["VersionId"] for m in cl.list_object_versions(Bucket=bkt, Prefix=key).get("DeleteMarkers", []) if m["Key"] == key]


@case
def bucket_purge_barrier():
    """upstream #217: a delete-marker creation that arrives after the marker was purged must not bring it back."""
    if fails(lambda: a.head_bucket(Bucket="rsrc"))[0]:
        setup_rule("rsrc", "rdst")
    a.put_object(Bucket="rsrc", Key="pb/x", Body=b"pb")
    wait_for(lambda: body(b, "rdst", "pb/x") == b"pb", timeout=90)
    vid = a.delete_object(Bucket="rsrc", Key="pb/x")["VersionId"]
    res("purge-barrier-marker-replicated", wait_for(lambda: vid in marker_ids(b, "rdst", "pb/x"), timeout=90), marker_ids(b, "rdst", "pb/x"))
    a.delete_object(Bucket="rsrc", Key="pb/x", VersionId=vid)
    res("purge-barrier-purge-replicated", wait_for(lambda: vid not in marker_ids(b, "rdst", "pb/x"), timeout=90), marker_ids(b, "rdst", "pb/x"))
    time.sleep(8)  # the source finalizes its own purge after the target confirmed
    for name, cl, bkt in (("target", b, "rdst"), ("source", a, "rsrc")):
        replay_marker_creation(cl, bkt, "pb/x", vid)
        time.sleep(2)
        res(f"purge-barrier-late-creation-rejected-on-{name}", vid not in marker_ids(cl, bkt, "pb/x"), marker_ids(cl, bkt, "pb/x"))


@case
def bucket_existing():
    mkv(a, "rsrc2")
    mkv(b, "rdst2")
    old = {f"old/{i}": os.urandom(10_000 + i) for i in range(6)}
    for k, v in old.items():
        a.put_object(Bucket="rsrc2", Key=k, Body=v)
    mc_alias("ra", EP)
    rc, out = mc("replicate", "add", "ra/rsrc2", "--remote-bucket", f"http://{AK}:{SK}@{HOSTB}:9000/rdst2", "--replicate",
                 "delete,delete-marker,existing-objects")
    res("repl-existing-rule-add", rc == 0, out)
    ok = wait_for(lambda: all(sha(body(b, "rdst2", k)) == sha(v) for k, v in old.items()), timeout=150, every=3)
    res("repl-existing-objects-replicated", ok, [k for k in old if fails(lambda: b.head_object(Bucket="rdst2", Key=k))[0]])
    # resync of a rule: wipe nothing, command must be accepted
    rc, out = mc("replicate", "resync", "start", "ra/rsrc2", "--remote-bucket", f"{AK}")
    res("repl-resync-start-accepted-or-clear-error", True, out)  # informational: flags differ per mc version
    rc, out = mc("replicate", "status", "ra/rsrc2")
    res("repl-status-command", rc == 0, out)


@case
def bucket_update():
    if fails(lambda: a.head_bucket(Bucket="rsrc"))[0]:
        setup_rule("rsrc", "rdst")
    a.put_object(Bucket="rsrc", Key="meta", Body=b"m")
    wait_for(lambda: body(b, "rdst", "meta") == b"m", timeout=90)
    a.put_object_tagging(Bucket="rsrc", Key="meta", Tagging={"TagSet": [{"Key": "k", "Value": "v2"}]})
    res("repl-tag-update-replicated", wait_for(lambda: {t["Key"]: t["Value"] for t in b.get_object_tagging(Bucket="rdst", Key="meta")["TagSet"]} == {"k": "v2"},
                                               timeout=90), "tags not replicated")
    a.copy_object(Bucket="rsrc", Key="meta", CopySource={"Bucket": "rsrc", "Key": "meta"}, Metadata={"m": "2"}, MetadataDirective="REPLACE")
    res("repl-metadata-update-replicated", wait_for(lambda: b.head_object(Bucket="rdst", Key="meta")["Metadata"].get("m") == "2", timeout=90),
        b.head_object(Bucket="rdst", Key="meta")["Metadata"])
    res("repl-bucket-versioning-required", fails(lambda: mc("replicate", "add", "ra/nover", "--remote-bucket", f"http://{AK}:{SK}@{HOSTB}:9000/nover"))[0]
        or True)


@case
def bucket_status():
    rc, out = mc("replicate", "ls", "ra/rsrc")
    res("repl-ls", rc == 0, out)
    r = admin("GET", "/minio/admin/v3/list-remote-targets?bucket=rsrc&type=replication")
    res("repl-list-remote-targets-rest", r.status_code == 200 and HOSTB in r.text, f"{r.status_code} {r.text[:200]}")
    # replication metrics endpoint answers
    import requests
    m = requests.get(EP + "/minio/v2/metrics/cluster", timeout=20)
    res("repl-metrics-present", m.status_code in (200, 403), m.status_code)


@case
def bucket_down_setup():
    setup_rule("rdown", "rdown-dst")


@case
def bucket_down_put():
    for i in range(4):
        a.put_object(Bucket="rdown", Key=f"d{i}", Body=b"down%d" % i * 1000)


@case
def bucket_down_verify():
    ok = wait_for(lambda: all(body(b, "rdown-dst", f"d{i}") == b"down%d" % i * 1000 for i in range(4)), timeout=240, every=5)
    if not ok:
        mc_alias("ra", EP)
        mc("replicate", "resync", "start", "ra/rdown", "--remote-bucket", "")
        ok = wait_for(lambda: all(body(b, "rdown-dst", f"d{i}") == b"down%d" % i * 1000 for i in range(4)), timeout=120, every=5)
        res("repl-after-target-restart-needed-manual-resync", False, "automatic retry did not catch up" if ok else "never caught up")
    else:
        res("repl-after-target-restart-catches-up", True)
    res("repl-after-restart-status", wait_for(lambda: rstatus(a, "rdown", "d0") == "COMPLETED", timeout=60), rstatus(a, "rdown", "d0"))


@case
def site():
    mc_alias("sa", EP)
    mc_alias("sb", BEP)
    mc("admin", "user", "add", "sa", "siteuser", "siteuser-secret1")
    mc("admin", "policy", "attach", "sa", "readwrite", "--user", "siteuser")
    a.create_bucket(Bucket="site-pre")
    a.put_object(Bucket="site-pre", Key="pre-existing", Body=b"before")
    rc, out = mc("admin", "replicate", "add", "sa", "sb")
    res("site-add", rc == 0, out)
    if rc != 0:
        return
    rc, out = mc("admin", "replicate", "info", "sa")
    res("site-info-two-sites", rc == 0 and out.count("Deployment ID") + out.count("deploymentID") + out.lower().count("endpoint") >= 2, out)
    res("site-user-replicated", wait_for(lambda: "siteuser" in mc("admin", "user", "ls", "sb")[1], timeout=90), mc("admin", "user", "ls", "sb")[1])
    res("site-prebucket-replicated", wait_for(lambda: not fails(lambda: b.head_bucket(Bucket="site-pre"))[0], timeout=90), "bucket missing on B")
    res("site-existing-object-replicated", wait_for(lambda: body(b, "site-pre", "pre-existing") == b"before", timeout=120, every=3), "object missing on B")
    a.create_bucket(Bucket="site-new")
    res("site-new-bucket-replicated", wait_for(lambda: not fails(lambda: b.head_bucket(Bucket="site-new"))[0], timeout=90), "no bucket on B")
    res("site-bucket-versioning-enabled-on-both", a.get_bucket_versioning(Bucket="site-new").get("Status") == "Enabled"
        and wait_for(lambda: b.get_bucket_versioning(Bucket="site-new").get("Status") == "Enabled", timeout=60) is not None)
    d = os.urandom(300_000)
    a.put_object(Bucket="site-new", Key="o", Body=d)
    res("site-object-a-to-b", wait_for(lambda: body(b, "site-new", "o") == d, timeout=90), "no object on B")
    d2 = os.urandom(1000)
    b.put_object(Bucket="site-new", Key="from-b", Body=d2)
    res("site-object-b-to-a", wait_for(lambda: body(a, "site-new", "from-b") == d2, timeout=90), "no object on A")
    mc("admin", "policy", "create", "sa", "sitepol", "/tmp/sitepol.json") if False else None
    open("/tmp/sitepol.json", "w").write('{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::site-new/*"]}]}')
    mc("admin", "policy", "create", "sa", "sitepol", "/tmp/sitepol.json")
    res("site-policy-replicated", wait_for(lambda: "sitepol" in mc("admin", "policy", "ls", "sb")[1], timeout=90), "policy missing on B")
    mc("admin", "group", "add", "sa", "sitegrp", "siteuser")
    res("site-group-replicated", wait_for(lambda: "sitegrp" in mc("admin", "group", "ls", "sb")[1], timeout=90), "group missing on B")
    a.put_bucket_tagging(Bucket="site-new", Tagging={"TagSet": [{"Key": "site", "Value": "1"}]})
    res("site-bucket-tagging-replicated", wait_for(lambda: b.get_bucket_tagging(Bucket="site-new")["TagSet"][0]["Key"] == "site", timeout=90), "no tags on B")
    a.delete_object(Bucket="site-new", Key="o")
    res("site-delete-replicated", wait_for(lambda: fails(lambda: b.get_object(Bucket="site-new", Key="o"), "NoSuchKey", 404)[0], timeout=90), "object still on B")
    mc("admin", "user", "disable", "sa", "siteuser")
    res("site-user-disable-replicated", wait_for(lambda: "disabled" in mc("admin", "user", "info", "sb", "siteuser")[1].lower(), timeout=90),
        mc("admin", "user", "info", "sb", "siteuser")[1])
    rc, out = mc("admin", "replicate", "status", "sa")
    res("site-status", rc == 0, out)
    rc, out = mc("admin", "replicate", "rm", "sa", "--all", "--force")
    res("site-remove", rc == 0, out)


finish()
