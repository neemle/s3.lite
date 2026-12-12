"""Identities, policies, stored settings of the admin API and the features nobody modifies later (tier, replication)."""
import time

import s3util
from admin import doc
from data_initial import mk, put, versioned
from data_modify import noise

ALL_S3 = doc(["s3:*"], "arn:aws:s3:::*")
HELPER = ("127.0.0.1:9100", "bedroot", "bedrootsecret1")


def user(op, admin, ctx, name):
    op("admin/user/" + name, admin.user_add, name, name + "-secret")
    ctx.users.add(name)
    ctx.creds["user " + name] = (name, name + "-secret")


def svc(op, admin, ctx, parent, ak, policy=None):
    op("admin/svc/" + ak, admin.svc_add, parent, ak, ak.lower() + "-secret", policy)
    ctx.svcs.add(ak)
    ctx.creds["svc " + ak] = (ak, ak.lower() + "-secret")


def sts(op, ctx, endpoint, label, ak, sk):
    r = op("admin/sts/" + label, s3util.client(endpoint, ak, sk, service="sts").assume_role,
           RoleArn="arn:aws:iam::0:role/unused", RoleSessionName="bed", DurationSeconds=43200)
    if r:
        c = r["Credentials"]
        ctx.creds["sts " + label] = (c["AccessKeyId"], c["SecretAccessKey"], c["SessionToken"])


def initial(op, admin, ctx, endpoint, c):
    for name, actions in [("bed-read", ["s3:GetObject", "s3:ListAllMyBuckets"]), ("bed-write", ["s3:PutObject"]),
                          ("bed-shared", ["s3:GetObject"])]:
        op("admin/policy/" + name, admin.policy_set, name, doc(actions, "arn:aws:s3:::*"))
        ctx.policies.add(name)
    for name in ("alice", "bruno", "carol", "toggle-b", "toggle-a", "doomed-b", "doomed-a"):
        user(op, admin, ctx, name)
    op("admin/attach/alice", admin.attach, "bed-read", user="alice")
    op("admin/attach/bruno", admin.attach, "bed-write", user="bruno")
    for name in ("toggle-b", "toggle-a", "doomed-b", "doomed-a"):
        op("admin/attach/" + name, admin.attach, "bed-shared", user=name)
    op("admin/group", admin.group_add, "bed-team", "carol")
    ctx.groups.add("bed-team")
    op("admin/group/attach", admin.attach, "bed-read", group="bed-team")
    op("admin/group-off", admin.group_add, "bed-off", "bruno")
    ctx.groups.add("bed-off")
    op("admin/group-off/disable", admin.group_status, "bed-off", False)
    svc(op, admin, ctx, "alice", "SVCALICE00001")
    svc(op, admin, ctx, "alice", "SVCNARROW0001", doc(["s3:ListAllMyBuckets"], "arn:aws:s3:::*"))
    for t in ("b", "a"):
        svc(op, admin, ctx, "alice", "SVCDOOMED%s001" % t.upper())
    sts(op, ctx, endpoint, "alice", "alice", "alice-secret")
    sts(op, ctx, endpoint, "root", "bedroot", "bedrootsecret1")

    mk(op, c, "quota")
    op("admin/quota", admin.quota_set, "quota", 512 * 1024 * 1024)
    ctx.quotas.add("quota")
    op("admin/config/scanner", admin.config_set, "scanner", speed="fast", alert_excess_versions="77")
    op("admin/config/api", admin.config_set, "api", stale_uploads_expiry="71h")
    if ctx.drives > 1:
        op("admin/config/storage_class", admin.config_set, "storage_class", rrs="EC:1")
        put(op, c, "plain", "rrs-configured", noise(200 * 1024, 11), StorageClass="REDUCED_REDUNDANCY")

    # a remote tier with one transitioned object, and a replication target: records a server must carry over unchanged
    op("admin/tier", admin.tier_add, "BEDTIER", "https://" + HELPER[0], HELPER[1], HELPER[2], "tierdst")
    mk(op, c, "tiered")
    op("lifecycle/tiered", c.put_bucket_lifecycle_configuration, Bucket="tiered", LifecycleConfiguration={"Rules": [
        {"ID": "away", "Status": "Enabled", "Filter": {"Prefix": "t/"}, "Transitions": [{"Days": 0, "StorageClass": "BEDTIER"}]}]})
    put(op, c, "tiered", "t/moved", noise(2 * 1024 * 1024, 12))
    put(op, c, "tiered", "stays", noise(1000, 13))
    for _ in range(60):
        try:
            if c.head_object(Bucket="tiered", Key="t/moved").get("StorageClass") == "BEDTIER":
                break
        except Exception:  # noqa: BLE001
            break
        time.sleep(1)
    else:
        op.results["tier/transition"] = "the object did not move to the tier within 60 s"
    mk(op, c, "repl")
    versioned(op, c, "repl")
    op("admin/replication", admin.replication_add, c, "repl", HELPER[0], HELPER[1], HELPER[2], "repldst")
    put(op, c, "repl", "replicated", b"has a replication status")
    time.sleep(3)


def modify(op, admin, ctx, endpoint, t):
    user(op, admin, ctx, "made-" + t)
    op("admin/policy/new", admin.policy_set, "bed-by-" + t, doc(["s3:GetObject", "s3:PutObject"], "arn:aws:s3:::cfg/*"))
    ctx.policies.add("bed-by-" + t)
    op("admin/attach/new", admin.attach, "bed-by-" + t, user="made-" + t)
    op("admin/user/disable", admin.user_status, "toggle-" + t, False)
    op("admin/user/remove", admin.user_remove, "doomed-" + t)
    op("admin/group/member", admin.group_add, "bed-team", "made-" + t)
    op("admin/group-off/enable", admin.group_status, "bed-off", t == "b")
    op("admin/svc/remove", admin.svc_remove, "SVCDOOMED%s001" % t.upper())
    svc(op, admin, ctx, "made-" + t, "SVCMADE%s00001" % t.upper())
    sts(op, ctx, endpoint, "made-" + t, "made-" + t, "made-%s-secret" % t)
    actions = ["s3:GetObject"] if t == "a" else ["s3:GetObject", "s3:PutObject"]
    op("admin/policy/update", admin.policy_set, "bed-shared", doc(actions, "arn:aws:s3:::*"))
    op("admin/tier-edit", admin.tier_edit, "BEDTIER", HELPER[1], HELPER[2])  # rewrites the stored tier configuration
    op("admin/quota", admin.quota_set, "quota", (600 if t == "b" else 700) * 1024 * 1024)
    op("admin/config/scanner", admin.config_set, "scanner", speed="slow" if t == "b" else "slowest", alert_excess_versions="88")
    time.sleep(2)
