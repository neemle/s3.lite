"""Wave 2 'core' cases on one single-drive server (scanner speed fastest, cycle 5 s, webhook target w1, OIDC fake, KMS key,
public prometheus, sftp/ftp) plus a second server ($TIER_EP, creds TAK/TSK) used as the ILM tier / batch replication target.
Cases: ilm_expiry ilm_transition lock usage_quota notify sts_assume_role sts_web_identity sftp ftp console metrics batch
Env: EP AK SK TIER_EP TAK TSK HOOK(http://hook:8080) OIDC(http://oidc:8080) HOSTN(core host name)."""
import datetime as dt
import io, json, os, re, time, xml.etree.ElementTree as ET
import requests
from w2lib import *  # noqa: F401,F403

TIER_EP, TAK, TSK = os.environ.get("TIER_EP", ""), os.environ.get("TAK", ""), os.environ.get("TSK", "")
HOOK, OIDC, HOSTN = os.environ.get("HOOK", ""), os.environ.get("OIDC", ""), os.environ.get("HOSTN", "")
s3 = s3client()
PAST = "2020-01-01T00:00:00.000Z"
LOCKERR = ("InvalidRequest", "AccessDenied", 400, 403)


def now():
    return dt.datetime.now(dt.timezone.utc)


def mkb(name, cl=None, **kw):
    try:
        (cl or s3).create_bucket(Bucket=name, **kw)
    except Exception as e:  # noqa: BLE001
        if code_of(e)[0] not in ("BucketAlreadyOwnedByYou", "BucketAlreadyExists"):
            raise


def keys(cl, b, prefix=""):
    return [o["Key"] for pg in cl.get_paginator("list_objects_v2").paginate(Bucket=b, Prefix=prefix) for o in pg.get("Contents", [])]


def lc(rule_id, prefix, **action):
    return {"Rules": [{"ID": rule_id, "Status": "Enabled", "Filter": {"Prefix": prefix}, **action}]}


@case
def ilm_expiry():
    mkb("ilm-exp")
    for k in ("exp/a", "exp/b", "keep/c"):
        s3.put_object(Bucket="ilm-exp", Key=k, Body=b"x" * 100)
    s3.put_bucket_lifecycle_configuration(Bucket="ilm-exp", LifecycleConfiguration=lc("r1", "exp/", Expiration={"Date": PAST}))
    gone = wait_for(lambda: keys(s3, "ilm-exp", "exp/") == [], timeout=180, every=3)
    res("ilm-expiry-fires-unversioned", gone, keys(s3, "ilm-exp"))
    res("ilm-expiry-keeps-other-prefix", keys(s3, "ilm-exp", "keep/") == ["keep/c"], keys(s3, "ilm-exp"))
    # versioned bucket: current version expiry = delete marker, old data stays as a noncurrent version
    mkb("ilm-ver")
    s3.put_bucket_versioning(Bucket="ilm-ver", VersioningConfiguration={"Status": "Enabled"})
    v = s3.put_object(Bucket="ilm-ver", Key="exp/v", Body=b"data")["VersionId"]
    s3.put_bucket_lifecycle_configuration(Bucket="ilm-ver", LifecycleConfiguration=lc("r1", "exp/", Expiration={"Date": PAST}))

    def marker():
        r = s3.list_object_versions(Bucket="ilm-ver", Prefix="exp/")
        return [m for m in r.get("DeleteMarkers", []) if m["IsLatest"]]
    res("ilm-expiry-versioned-delete-marker", wait_for(marker, timeout=180, every=3) is not None, "no delete marker")
    res("ilm-expiry-versioned-old-version-kept", s3.get_object(Bucket="ilm-ver", Key="exp/v", VersionId=v)["Body"].read() == b"data")
    res("ilm-config-roundtrip", s3.get_bucket_lifecycle_configuration(Bucket="ilm-ver")["Rules"][0]["ID"] == "r1")


@case
def ilm_transition():
    t3 = s3client(TIER_EP, TAK, TSK)
    mkb("ilm-tier")
    mkb("tierbkt", t3)
    mc_alias("w2")
    rc, out = mc("ilm", "tier", "add", "minio", "w2", "TIERA", "--endpoint", TIER_EP, "--access-key", TAK, "--secret-key", TSK,
                 "--bucket", "tierbkt", "--prefix", "pfx/", "--region", "us-east-1")
    res("tier-add", rc == 0, out)
    rc, out = mc("ilm", "tier", "ls", "w2")
    res("tier-ls", rc == 0 and "TIERA" in out, out)
    rc, out = mc("ilm", "tier", "verify", "w2", "TIERA")
    res("tier-verify", rc == 0, out)
    big = os.urandom(300_000)
    s3.put_object(Bucket="ilm-tier", Key="t/obj", Body=big)
    s3.put_object(Bucket="ilm-tier", Key="t/small", Body=b"tiny")
    s3.put_bucket_lifecycle_configuration(Bucket="ilm-tier", LifecycleConfiguration=lc("tr", "t/", Transitions=[{"Date": PAST, "StorageClass": "TIERA"}]))

    def tiered():
        return s3.head_object(Bucket="ilm-tier", Key="t/obj").get("StorageClass") == "TIERA"
    t0 = time.time()
    remote_at = wait_for(lambda: time.time() if keys(t3, "tierbkt", "pfx/") else None, timeout=240, every=2)
    print("   transition: remote object appeared after", round((remote_at or time.time()) - t0), "s")
    res("ilm-transition-fires", remote_at is not None, "no object on the tier")
    h = s3.head_object(Bucket="ilm-tier", Key="t/obj")
    res("ilm-transition-head-storage-class", wait_for(tiered, timeout=30, every=1), h["ResponseMetadata"]["HTTPHeaders"])
    got = s3.get_object(Bucket="ilm-tier", Key="t/obj")["Body"].read()
    res("ilm-transitioned-get-through-tier", sha(got) == sha(big), len(got))
    res("ilm-transitioned-range-get", s3.get_object(Bucket="ilm-tier", Key="t/obj", Range="bytes=1000-1999")["Body"].read() == big[1000:2000])
    remote = keys(t3, "tierbkt", "pfx/")
    res("ilm-tier-object-exists-remote", len(remote) >= 1, remote)
    res("ilm-small-readable", s3.get_object(Bucket="ilm-tier", Key="t/small")["Body"].read() == b"tiny")
    # expiry of the transitioned data removes the remote copy too
    s3.put_bucket_lifecycle_configuration(Bucket="ilm-tier", LifecycleConfiguration=lc("ex", "t/", Expiration={"Date": PAST}))
    res("ilm-expiry-of-transitioned", wait_for(lambda: keys(s3, "ilm-tier", "t/") == [], timeout=180, every=3), keys(s3, "ilm-tier"))
    res("ilm-remote-object-removed", wait_for(lambda: keys(t3, "tierbkt", "pfx/") == [], timeout=120, every=3), keys(t3, "tierbkt", "pfx/"))
    rc, out = mc("ilm", "tier", "rm", "w2", "TIERA")
    res("tier-rm-unused", rc == 0, out)


@case
def lock():
    mkb("lock-b", ObjectLockEnabledForBucket=True)
    cfg = s3.get_object_lock_configuration(Bucket="lock-b")["ObjectLockConfiguration"]
    res("lock-bucket-enabled", cfg.get("ObjectLockEnabled") == "Enabled", cfg)
    until = now() + dt.timedelta(days=1)
    cv = s3.put_object(Bucket="lock-b", Key="comp", Body=b"c", ObjectLockMode="COMPLIANCE", ObjectLockRetainUntilDate=until)["VersionId"]
    ok, c = fails(lambda: s3.delete_object(Bucket="lock-b", Key="comp", VersionId=cv), *LOCKERR)
    res("lock-compliance-delete-refused", ok, c)
    ok, c = fails(lambda: s3.delete_object(Bucket="lock-b", Key="comp", VersionId=cv, BypassGovernanceRetention=True), *LOCKERR)
    res("lock-compliance-bypass-refused", ok, c)
    h = s3.head_object(Bucket="lock-b", Key="comp", VersionId=cv)
    res("lock-head-mode", h.get("ObjectLockMode") == "COMPLIANCE" and "ObjectLockRetainUntilDate" in h, h)
    ok, c = fails(lambda: s3.put_object_retention(Bucket="lock-b", Key="comp", VersionId=cv,
                                                  Retention={"Mode": "COMPLIANCE", "RetainUntilDate": now() + dt.timedelta(hours=1)}))
    res("lock-compliance-shorten-refused", ok, c)
    s3.put_object_retention(Bucket="lock-b", Key="comp", VersionId=cv, Retention={"Mode": "COMPLIANCE", "RetainUntilDate": until + dt.timedelta(days=1)})
    res("lock-compliance-extend-ok", True)
    ok, c = fails(lambda: s3.put_object_retention(Bucket="lock-b", Key="comp", VersionId=cv,
                                                  Retention={"Mode": "GOVERNANCE", "RetainUntilDate": until + dt.timedelta(days=5)}))
    res("lock-compliance-to-governance-refused", ok, c)
    d = s3.delete_objects(Bucket="lock-b", Delete={"Objects": [{"Key": "comp", "VersionId": cv}]})
    res("lock-bulk-delete-per-key-error", len(d.get("Errors", [])) == 1 and not d.get("Deleted"), d)
    dm = s3.delete_object(Bucket="lock-b", Key="comp")
    res("lock-delete-without-version-makes-marker", dm.get("DeleteMarker") is True, dm)
    res("lock-data-intact-after-marker", s3.get_object(Bucket="lock-b", Key="comp", VersionId=cv)["Body"].read() == b"c")
    gv = s3.put_object(Bucket="lock-b", Key="gov", Body=b"g", ObjectLockMode="GOVERNANCE", ObjectLockRetainUntilDate=until)["VersionId"]
    ok, c = fails(lambda: s3.delete_object(Bucket="lock-b", Key="gov", VersionId=gv), *LOCKERR)
    res("lock-governance-delete-refused", ok, c)
    s3.delete_object(Bucket="lock-b", Key="gov", VersionId=gv, BypassGovernanceRetention=True)
    res("lock-governance-bypass-allowed-for-root", fails(lambda: s3.head_object(Bucket="lock-b", Key="gov", VersionId=gv))[0])
    lv = s3.put_object(Bucket="lock-b", Key="hold", Body=b"h", ObjectLockLegalHoldStatus="ON")["VersionId"]
    res("lock-legalhold-get", s3.get_object_legal_hold(Bucket="lock-b", Key="hold", VersionId=lv)["LegalHold"]["Status"] == "ON")
    ok, c = fails(lambda: s3.delete_object(Bucket="lock-b", Key="hold", VersionId=lv), *LOCKERR)
    res("lock-legalhold-delete-refused", ok, c)
    ok, c = fails(lambda: s3.delete_object(Bucket="lock-b", Key="hold", VersionId=lv, BypassGovernanceRetention=True), *LOCKERR)
    res("lock-legalhold-bypass-refused", ok, c)
    s3.put_object_legal_hold(Bucket="lock-b", Key="hold", VersionId=lv, LegalHold={"Status": "OFF"})
    s3.delete_object(Bucket="lock-b", Key="hold", VersionId=lv)
    res("lock-legalhold-off-delete-ok", fails(lambda: s3.head_object(Bucket="lock-b", Key="hold", VersionId=lv))[0])
    s3.put_object_lock_configuration(Bucket="lock-b", ObjectLockConfiguration={
        "ObjectLockEnabled": "Enabled", "Rule": {"DefaultRetention": {"Mode": "GOVERNANCE", "Days": 1}}})
    dv = s3.put_object(Bucket="lock-b", Key="dflt", Body=b"d")["VersionId"]
    h = s3.head_object(Bucket="lock-b", Key="dflt", VersionId=dv)
    res("lock-default-retention-applied", h.get("ObjectLockMode") == "GOVERNANCE", h)
    ok, c = fails(lambda: s3.delete_object(Bucket="lock-b", Key="dflt", VersionId=dv), *LOCKERR)
    res("lock-default-retention-delete-refused", ok, c)
    mkb("nolock")
    ok, c = fails(lambda: s3.put_object(Bucket="nolock", Key="k", Body=b"x", ObjectLockMode="GOVERNANCE", ObjectLockRetainUntilDate=until))
    res("lock-header-on-plain-bucket-refused", ok, c)
    mc_alias("w2")
    mc("admin", "user", "add", "w2", "locku", "locku-secret1")
    open("/tmp/lockpol.json", "w").write(json.dumps({"Version": "2012-10-17", "Statement": [{"Effect": "Allow", "Action": [
        "s3:GetObject", "s3:PutObject", "s3:DeleteObject", "s3:DeleteObjectVersion", "s3:GetBucketObjectLockConfiguration"], "Resource": ["arn:aws:s3:::*"]}]}))
    mc("admin", "policy", "create", "w2", "lockpol", "/tmp/lockpol.json")
    mc("admin", "policy", "attach", "w2", "lockpol", "--user", "locku")
    lu = s3client(ak="locku", sk="locku-secret1")
    gv2 = s3.put_object(Bucket="lock-b", Key="gov2", Body=b"g", ObjectLockMode="GOVERNANCE", ObjectLockRetainUntilDate=until)["VersionId"]
    ok, c = fails(lambda: lu.delete_object(Bucket="lock-b", Key="gov2", VersionId=gv2, BypassGovernanceRetention=True), *LOCKERR)
    res("lock-governance-bypass-needs-permission", ok, c)
    # a lock-enabled bucket cannot suspend versioning
    ok, c = fails(lambda: s3.put_bucket_versioning(Bucket="lock-b", VersioningConfiguration={"Status": "Suspended"}))
    res("lock-bucket-cannot-suspend-versioning", ok, c)


@case
def usage_quota():
    mkb("usage-b")
    for i in range(5):
        s3.put_object(Bucket="usage-b", Key=f"o{i}", Body=b"u" * 200_000)

    def usage():
        r = admin("GET", "/minio/admin/v3/datausageinfo")
        if r.status_code != 200:
            return None
        d = r.json()
        b = (d.get("bucketsUsageInfo") or {}).get("usage-b")
        return d if b and b.get("objectsCount", 0) >= 5 else None
    d = wait_for(usage, timeout=180, every=3)
    res("usage-datausageinfo-sees-bucket", d is not None, admin("GET", "/minio/admin/v3/datausageinfo").text[:300])
    if d:
        b = d["bucketsUsageInfo"]["usage-b"]
        res("usage-bytes-match", b.get("size") == 1_000_000, b)
        res("usage-totals", d.get("objectsCount", 0) >= 5 and d.get("objectsTotalSize", 0) >= 1_000_000,
            {k: d.get(k) for k in ("objectsCount", "objectsTotalSize")})
    mc_alias("w2")
    mkb("quota-b")
    rc, out = mc("quota", "set", "w2/quota-b", "--size", "1MiB")
    res("quota-set", rc == 0, out)
    rc, out = mc("quota", "info", "w2/quota-b")
    res("quota-info", rc == 0 and "1" in out, out)
    ok, c = fails(lambda: s3.put_object(Bucket="quota-b", Key="toobig", Body=os.urandom(1_500_000)), "XMinioAdminBucketQuotaExceeded", 400)
    res("quota-single-put-over-quota-refused", ok, c)   # the incoming size counts against the quota
    s3.put_object(Bucket="quota-b", Key="first", Body=os.urandom(800_000))   # allowed: usage was 0

    def refused():
        return fails(lambda: s3.put_object(Bucket="quota-b", Key="second", Body=b"x" * 400_000), "XMinioAdminBucketQuotaExceeded", 400)[0]
    res("quota-enforced-after-scan", wait_for(refused, timeout=180, every=3), "PUT beyond quota still accepted")
    rc, out = mc("quota", "clear", "w2/quota-b")
    res("quota-clear", rc == 0, out)
    res("quota-cleared-put-allowed", wait_for(lambda: s3.put_object(Bucket="quota-b", Key="third", Body=b"x" * 10), timeout=60, every=2))


def hook_records():
    return [r for e in requests.get(HOOK + "/events", timeout=10).json() for r in e.get("Records", [])]


@case
def notify():
    requests.delete(HOOK + "/events")
    mkb("notify-b")
    arn = "arn:minio:sqs::w1:webhook"
    s3.put_bucket_notification_configuration(Bucket="notify-b", NotificationConfiguration={"QueueConfigurations": [
        {"Id": "q1", "QueueArn": arn, "Events": ["s3:ObjectCreated:*", "s3:ObjectRemoved:*"]}]})
    got = s3.get_bucket_notification_configuration(Bucket="notify-b").get("QueueConfigurations", [{}])
    res("notify-config-roundtrip", got[0].get("QueueArn") == arn, got)
    s3.put_object(Bucket="notify-b", Key="dir/a b.txt", Body=b"hello")
    u = s3.create_multipart_upload(Bucket="notify-b", Key="mp")["UploadId"]
    p = s3.upload_part(Bucket="notify-b", Key="mp", UploadId=u, PartNumber=1, Body=b"m" * (5 * 1024 * 1024))["ETag"]
    s3.complete_multipart_upload(Bucket="notify-b", Key="mp", UploadId=u, MultipartUpload={"Parts": [{"PartNumber": 1, "ETag": p}]})
    s3.copy_object(Bucket="notify-b", Key="copy", CopySource={"Bucket": "notify-b", "Key": "dir/a b.txt"})
    s3.delete_object(Bucket="notify-b", Key="dir/a b.txt")
    recs = wait_for(lambda: hook_records() if len(hook_records()) >= 4 else None, timeout=60, every=1) or hook_records()
    names = sorted(r["eventName"] for r in recs)
    res("notify-four-events", len(recs) == 4, names)
    res("notify-event-kinds", names == sorted(["s3:ObjectCreated:Put", "s3:ObjectCreated:CompleteMultipartUpload", "s3:ObjectCreated:Copy",
                                               "s3:ObjectRemoved:Delete"]), names)
    put = [r for r in recs if r["eventName"] == "s3:ObjectCreated:Put"]
    res("notify-record-fields", bool(put) and put[0]["s3"]["bucket"]["name"] == "notify-b" and put[0]["s3"]["object"]["key"] == "dir%2Fa+b.txt"
        and put[0]["s3"]["object"].get("size") == 5 and put[0]["eventSource"] == "minio:s3", put[:1])
    res("notify-eventversion", all(r.get("eventVersion") == "2.0" for r in recs))
    requests.delete(HOOK + "/events")
    mkb("notify-none")
    s3.put_object(Bucket="notify-none", Key="k", Body=b"x")
    time.sleep(3)
    res("notify-no-config-no-event", requests.get(HOOK + "/events").json() == [], requests.get(HOOK + "/events").text[:200])
    ok, c = fails(lambda: s3.put_bucket_notification_configuration(Bucket="notify-b", NotificationConfiguration={"QueueConfigurations": [
        {"QueueArn": "arn:minio:sqs::nope:webhook", "Events": ["s3:ObjectCreated:*"]}]}), "InvalidArgument", 400)
    res("notify-unknown-arn-refused", ok, c)


def xml_creds(text):
    root = ET.fromstring(text)
    ns = {"n": root.tag.split("}")[0].strip("{")}
    c = root.find(".//n:Credentials", ns)
    return {k: c.find(f"n:{k}", ns).text for k in ("AccessKeyId", "SecretAccessKey", "SessionToken", "Expiration")}


def client_of(c):
    return s3client(ak=c["AccessKeyId"], sk=c["SecretAccessKey"], token=c["SessionToken"])


@case
def sts_assume_role():
    mkb("sts-b")
    s3.put_object(Bucket="sts-b", Key="obj", Body=b"sts")
    mc_alias("w2")
    mc("admin", "user", "add", "w2", "stsu", "stsu-secret123")
    mc("admin", "policy", "attach", "w2", "readwrite", "--user", "stsu")
    sts = boto3.client("sts", endpoint_url=EP, aws_access_key_id="stsu", aws_secret_access_key="stsu-secret123", region_name="us-east-1")
    r = sts.assume_role(RoleArn="arn:xxx:xxx:xxx:xxxx", RoleSessionName="smoke", DurationSeconds=900)
    c = r["Credentials"]
    res("sts-assume-role-creds", c["AccessKeyId"] and c["SessionToken"] and c["SecretAccessKey"], r)
    print("   AssumedRoleUser:", r.get("AssumedRoleUser"))
    t = s3client(ak=c["AccessKeyId"], sk=c["SecretAccessKey"], token=c["SessionToken"])
    t.put_object(Bucket="sts-b", Key="by-sts", Body=b"1")
    res("sts-assume-role-inherits-readwrite", t.get_object(Bucket="sts-b", Key="by-sts")["Body"].read() == b"1")
    pol = json.dumps({"Version": "2012-10-17", "Statement": [{"Effect": "Allow", "Action": ["s3:GetObject", "s3:ListBucket"], "Resource": ["arn:aws:s3:::*"]}]})
    c2 = sts.assume_role(RoleArn="arn:xxx:xxx:xxx:xxxx", RoleSessionName="ro", Policy=pol, DurationSeconds=900)["Credentials"]
    t2 = client_of(c2)
    res("sts-session-policy-allows-read", t2.get_object(Bucket="sts-b", Key="obj")["Body"].read() == b"sts")
    ok, cc = fails(lambda: t2.put_object(Bucket="sts-b", Key="denied", Body=b"x"), "AccessDenied", 403)
    res("sts-session-policy-denies-write", ok, cc)
    bad = s3client(ak=c["AccessKeyId"], sk=c["SecretAccessKey"], token="not-a-token")
    ok, cc = fails(lambda: bad.list_buckets(), "InvalidToken", "AccessDenied", "InvalidAccessKeyId", 400, 403)
    res("sts-bad-session-token-refused", ok, cc)
    no_token = s3client(ak=c["AccessKeyId"], sk=c["SecretAccessKey"])
    ok, cc = fails(lambda: no_token.list_buckets(), "InvalidToken", "AccessDenied", "InvalidAccessKeyId", 400, 403)
    res("sts-missing-session-token-refused", ok, cc)
    ok, cc = fails(lambda: sts.assume_role(RoleArn="arn:xxx:xxx:xxx:xxxx", RoleSessionName="x", DurationSeconds=60))
    res("sts-duration-below-min-refused", ok, cc)
    mc("admin", "user", "disable", "w2", "stsu")
    ok, cc = fails(lambda: t.list_buckets(), "AccessDenied", "InvalidAccessKeyId", "InvalidToken", 403, 400)
    res("sts-parent-disabled-session-dead", ok, cc)
    mc("admin", "user", "enable", "w2", "stsu")
    rr = boto3.client("sts", endpoint_url=EP, aws_access_key_id=AK, aws_secret_access_key=SK, region_name="us-east-1")
    ok, cc = fails(lambda: rr.assume_role(RoleArn="arn:xxx:xxx:xxx:xxxx", RoleSessionName="x", DurationSeconds=900))
    res("sts-root-assume-role-refused", ok, cc)


def web_identity(**kw):
    tok = requests.get(OIDC + "/mint", params=kw, timeout=10).text
    return requests.post(EP, data={"Action": "AssumeRoleWithWebIdentity", "Version": "2011-06-15", "WebIdentityToken": tok,
                                   "DurationSeconds": "900"}, timeout=30)


@case
def sts_web_identity():
    mkb("oidc-b")
    s3.put_object(Bucket="oidc-b", Key="o", Body=b"oidc")
    r = web_identity(sub="alice", policy="readonly")
    res("oidc-assume-readonly", r.status_code == 200, f"{r.status_code} {r.text[:300]}")
    if r.status_code == 200:
        t = client_of(xml_creds(r.text))
        res("oidc-readonly-can-read", t.get_object(Bucket="oidc-b", Key="o")["Body"].read() == b"oidc")
        ok, cc = fails(lambda: t.put_object(Bucket="oidc-b", Key="w", Body=b"x"), "AccessDenied", 403)
        res("oidc-readonly-cannot-write", ok, cc)
    r = web_identity(sub="bob", policy="readwrite")
    res("oidc-assume-readwrite", r.status_code == 200, f"{r.status_code} {r.text[:300]}")
    if r.status_code == 200:
        client_of(xml_creds(r.text)).put_object(Bucket="oidc-b", Key="w", Body=b"x")
        res("oidc-readwrite-can-write", True)
    r = web_identity(sub="mallory", policy="readwrite", bad="1")
    res("oidc-bad-signature-refused", r.status_code in (400, 401, 403), f"{r.status_code} {r.text[:200]}")
    r = web_identity(sub="old", policy="readwrite", exp="-100")
    res("oidc-expired-token-refused", r.status_code in (400, 401, 403), f"{r.status_code} {r.text[:200]}")
    r = web_identity(sub="x", policy="readwrite", aud="someone-else")
    res("oidc-wrong-audience-refused", r.status_code in (400, 401, 403), f"{r.status_code} {r.text[:200]}")
    r = web_identity(sub="x", policy="nosuchpolicy")
    if r.status_code == 200:
        ok, cc = fails(lambda: client_of(xml_creds(r.text)).list_objects_v2(Bucket="oidc-b"), "AccessDenied", 403)
        res("oidc-unknown-policy-no-access", ok, cc)
    else:
        res("oidc-unknown-policy-no-access", r.status_code in (400, 403), r.text[:200])
    r = requests.post(EP, data={"Action": "AssumeRoleWithWebIdentity", "Version": "2011-06-15", "WebIdentityToken": "garbage.token.value"}, timeout=30)
    res("oidc-garbage-token-refused", r.status_code in (400, 401, 403), f"{r.status_code} {r.text[:200]}")


@case
def sftp():
    import paramiko
    mkb("sftpb")
    t = paramiko.Transport((HOSTN, 8022))
    t.connect(username=AK, password=SK)
    c = paramiko.SFTPClient.from_transport(t)
    res("sftp-root-lists-buckets", "sftpb" in c.listdir("/"), c.listdir("/"))
    data = os.urandom(3 * 1024 * 1024 + 7)
    c.putfo(io.BytesIO(data), "/sftpb/up/file.bin")
    got = s3.get_object(Bucket="sftpb", Key="up/file.bin")["Body"].read()
    res("sftp-put-visible-via-s3", sha(got) == sha(data), len(got))
    bio = io.BytesIO()
    c.getfo("/sftpb/up/file.bin", bio)
    res("sftp-get-matches", sha(bio.getvalue()) == sha(data))
    res("sftp-stat-size", c.stat("/sftpb/up/file.bin").st_size == len(data))
    res("sftp-listdir-prefix", c.listdir("/sftpb/up") == ["file.bin"], c.listdir("/sftpb/up"))
    s3.put_object(Bucket="sftpb", Key="from-s3", Body=b"s3data")
    bio = io.BytesIO()
    c.getfo("/sftpb/from-s3", bio)
    res("sftp-get-s3-written", bio.getvalue() == b"s3data")
    c.remove("/sftpb/up/file.bin")
    res("sftp-remove", fails(lambda: s3.head_object(Bucket="sftpb", Key="up/file.bin"))[0])
    try:
        c.mkdir("/sftpnew")
        res("sftp-mkdir-makes-bucket", "sftpnew" in [b["Name"] for b in s3.list_buckets()["Buckets"]])
    except Exception as e:  # noqa: BLE001
        res("sftp-mkdir-makes-bucket", False, e)
    t.close()
    t2 = paramiko.Transport((HOSTN, 8022))
    try:
        t2.connect(username=AK, password="wrong-password")
        res("sftp-wrong-password-refused", False, "connected")
    except paramiko.AuthenticationException:
        res("sftp-wrong-password-refused", True)
    mc_alias("w2")
    mc("admin", "user", "add", "w2", "sftpro", "sftpro-secret1")
    mc("admin", "policy", "attach", "w2", "readonly", "--user", "sftpro")
    t3 = paramiko.Transport((HOSTN, 8022))
    t3.connect(username="sftpro", password="sftpro-secret1")
    c3 = paramiko.SFTPClient.from_transport(t3)
    bio = io.BytesIO()
    c3.getfo("/sftpb/from-s3", bio)
    res("sftp-readonly-user-reads", bio.getvalue() == b"s3data")
    try:
        c3.putfo(io.BytesIO(b"x"), "/sftpb/ro.txt")
        res("sftp-readonly-user-write-refused", False, "written")
    except Exception as e:  # noqa: BLE001
        res("sftp-readonly-user-write-refused", True, e)
    t3.close()


@case
def ftp():
    import ftplib
    mkb("ftpb")
    f = ftplib.FTP()
    f.connect(HOSTN, 8021, timeout=30)
    f.login(AK, SK)
    f.set_pasv(True)
    f.cwd("/ftpb")
    data = os.urandom(2 * 1024 * 1024 + 3)
    f.storbinary("STOR ftpfile.bin", io.BytesIO(data))
    res("ftp-put-visible-via-s3", sha(s3.get_object(Bucket="ftpb", Key="ftpfile.bin")["Body"].read()) == sha(data))
    bio = io.BytesIO()
    f.retrbinary("RETR ftpfile.bin", bio.write)
    res("ftp-get-matches", sha(bio.getvalue()) == sha(data))
    res("ftp-nlst", "ftpfile.bin" in [n.split("/")[-1] for n in f.nlst()], f.nlst())
    res("ftp-size", f.size("ftpfile.bin") == len(data))
    f.delete("ftpfile.bin")
    res("ftp-delete", fails(lambda: s3.head_object(Bucket="ftpb", Key="ftpfile.bin"))[0])
    f.quit()
    g = ftplib.FTP()
    g.connect(HOSTN, 8021, timeout=30)
    try:
        g.login(AK, "wrong-password")
        res("ftp-wrong-password-refused", False, "logged in")
    except ftplib.error_perm:
        res("ftp-wrong-password-refused", True)


@case
def console():
    base = f"http://{HOSTN}:9001"
    r = requests.post(base + "/api/v1/login", json={"accessKey": AK, "secretKey": SK}, timeout=20)
    res("console-login", r.status_code in (200, 204) and "token" in r.cookies, f"{r.status_code} {r.text[:200]} {dict(r.headers)}")
    ck = r.cookies
    r = requests.post(base + "/api/v1/login", json={"accessKey": AK, "secretKey": "wrong-secret-xx"}, timeout=20)
    res("console-login-wrong-secret-refused", r.status_code in (401, 403), f"{r.status_code} {r.text[:200]}")
    r = requests.get(base + "/api/v1/session", cookies=ck, timeout=20)
    res("console-session", r.status_code == 200 and r.json().get("status") == "ok", f"{r.status_code} {r.text[:300]}")
    mkb("console-pre")
    r = requests.get(base + "/api/v1/buckets", cookies=ck, timeout=20)
    names = [b["name"] for b in (r.json().get("buckets") or [])] if r.status_code == 200 else []
    res("console-list-buckets", r.status_code == 200 and "console-pre" in names, f"{r.status_code} {r.text[:300]}")
    r = requests.post(base + "/api/v1/buckets", json={"name": "console-made"}, cookies=ck, timeout=20)
    res("console-make-bucket", r.status_code in (200, 201) and "console-made" in [b["Name"] for b in s3.list_buckets()["Buckets"]],
        f"{r.status_code} {r.text[:300]}")
    s3.put_object(Bucket="console-made", Key="seen.txt", Body=b"console")
    r = requests.get(base + "/api/v1/buckets/console-made/objects", cookies=ck, timeout=20)
    res("console-list-objects", r.status_code == 200 and "seen.txt" in r.text, f"{r.status_code} {r.text[:300]}")
    r = requests.get(base + "/api/v1/session", timeout=20)
    res("console-session-without-cookie-refused", r.status_code in (401, 403), r.status_code)
    r = requests.get(base + "/api/v1/buckets", timeout=20)
    res("console-buckets-without-cookie-refused", r.status_code in (401, 403), r.status_code)
    r = requests.post(base + "/api/v1/logout", cookies=ck, timeout=20)
    res("console-logout", r.status_code in (200, 204), f"{r.status_code} {r.text[:200]}")
    r = requests.get(base + "/api/v1/nosuchroute", cookies=ck, timeout=20)
    res("console-unknown-route-404", r.status_code in (401, 404), r.status_code)


PROM = re.compile(r'^[a-zA-Z_:][a-zA-Z0-9_:]*(\{[^}]*\})? (-?[0-9.]+([eE][-+]?[0-9]+)?|NaN|[-+]Inf)( [0-9]+)?$')


def bad_lines(text):
    return [l for l in text.splitlines() if l and not l.startswith("#") and not PROM.match(l)]


@case
def metrics():
    want = {"cluster": ["minio_cluster_", "minio_s3_requests"], "node": ["minio_node_", "minio_s3_"], "bucket": ["minio_bucket_"],
            "resource": ["minio_node_"]}
    for name, prefixes in want.items():
        r = requests.get(f"{EP}/minio/v2/metrics/{name}", timeout=30)
        lines = [l for l in r.text.splitlines() if l and not l.startswith("#")] if r.status_code == 200 else []
        res(f"metrics-v2-{name}-200-nonempty", r.status_code == 200 and len(lines) > 0, f"{r.status_code} {r.text[:150]}")
        res(f"metrics-v2-{name}-valid-exposition", not bad_lines(r.text), bad_lines(r.text)[:3])
        res(f"metrics-v2-{name}-content-type", r.headers.get("Content-Type", "").startswith("text/plain"), r.headers.get("Content-Type"))
        res(f"metrics-v2-{name}-names", any(l.startswith(p) for l in lines for p in prefixes), lines[:3])
    r = requests.get(EP + "/minio/v2/metrics/cluster", timeout=30)
    res("metrics-cluster-usage-after-scan", "minio_cluster_usage_object_total" in r.text, r.text[:100])
    r = requests.get(EP + "/minio/metrics/v3", timeout=30)
    res("metrics-v3-root", r.status_code == 200 and len(r.text) > 0, f"{r.status_code} {r.text[:200]}")
    res("metrics-v3-valid-exposition", r.status_code != 200 or not bad_lines(r.text), bad_lines(r.text)[:3])
    for sub in ("api/requests", "system/process", "system/memory", "cluster/health", "bucket/api", "scanner", "ilm", "replication",
                "cluster/usage/objects", "audit", "logger/webhook", "notification"):
        r = requests.get(f"{EP}/minio/metrics/v3/{sub}", timeout=30)
        res(f"metrics-v3-{sub.replace('/', '-')}", r.status_code in (200, 404) and (r.status_code == 404 or not bad_lines(r.text)),
            f"{r.status_code} {bad_lines(r.text)[:2]} {r.text[:100]}")
    r = requests.get(EP + "/minio/v2/metrics/cluster", headers={"Authorization": "Bearer not-a-jwt"}, timeout=30)
    res("metrics-public-ignores-bad-bearer", r.status_code in (200, 401, 403), r.status_code)


def job_id(out):
    m = re.search(r"`([^`]+)`", out)
    return m.group(1) if m else None


def run_batch(name, yaml, timeout=150):
    open(f"/tmp/{name}.yaml", "w").write(yaml)
    rc, out = mc("batch", "start", "w2", f"/tmp/{name}.yaml")
    res(f"batch-{name}-start", rc == 0, out)
    jid = job_id(out)
    print("   batch start output:", out.replace(chr(10), " | ")[:200], "-> id", jid)

    def done():
        _, o = mc("batch", "list", "w2")
        row = [l for l in o.splitlines() if jid and jid in l]
        return row[0] if row and re.search(r"complete|fail|finish", row[0], re.I) else None
    st = wait_for(done, timeout=timeout, every=3) if rc == 0 else None
    res(f"batch-{name}-completes", st is not None and not re.search(r"fail", st, re.I), st)
    return jid


@case
def batch():
    t3 = s3client(TIER_EP, TAK, TSK)
    for b in ("bsrc", "bexp", "bkr"):
        mkb(b)
    mkb("bdst", t3)
    mc_alias("w2")
    for i in range(4):
        s3.put_object(Bucket="bexp", Key=f"tmp/f{i}.tmp", Body=b"t")
    s3.put_object(Bucket="bexp", Key="tmp/keep.txt", Body=b"k")
    time.sleep(2)
    jid = run_batch("expire", "expire:\n  apiVersion: v1\n  bucket: bexp\n  prefix: tmp/\n  rules:\n    - type: object\n      name: \"*.tmp\"\n"
                              "      olderThan: 1s\n")
    res("batch-expire-removed-matching-only", keys(s3, "bexp") == ["tmp/keep.txt"], keys(s3, "bexp"))
    rc, out = mc("batch", "list", "w2")
    res("batch-list-shows-job", rc == 0 and jid in out, out)
    rc, out = mc("batch", "describe", "w2", jid)
    print("   batch describe of a finished job:", rc, out.replace(chr(10), " | ")[:200])
    r = admin("GET", "/minio/admin/v3/status-job?jobId=" + __import__("urllib.parse").parse.quote(jid, safe=""))
    res("batch-status-rest", r.status_code == 200 and jid in r.text, f"{r.status_code} {r.text[:200]}")
    blobs = {f"r/{i}": os.urandom(50_000 + i) for i in range(5)}
    for k, v in blobs.items():
        s3.put_object(Bucket="bsrc", Key=k, Body=v)
    run_batch("replicate", f"replicate:\n  apiVersion: v1\n  source:\n    type: minio\n    bucket: bsrc\n    prefix: r/\n  target:\n"
                           f"    type: minio\n    bucket: bdst\n    endpoint: {TIER_EP}\n    credentials:\n      accessKey: {TAK}\n"
                           f"      secretKey: {TSK}\n")
    res("batch-replicate-target-has-objects", wait_for(lambda: sorted(keys(t3, "bdst", "r/")) == sorted(blobs), timeout=30, every=2),
        keys(t3, "bdst"))
    ok = all(sha(t3.get_object(Bucket="bdst", Key=k)["Body"].read()) == sha(v) for k, v in blobs.items()) if keys(t3, "bdst", "r/") else False
    res("batch-replicate-content-identical", ok)
    for i in range(3):
        s3.put_object(Bucket="bkr", Key=f"e{i}", Body=b"enc%d" % i, ServerSideEncryption="AES256")
    run_batch("keyrotate", "keyrotate:\n  apiVersion: v1\n  bucket: bkr\n  prefix: \"\"\n  encryption:\n    type: sse-s3\n")
    res("batch-keyrotate-objects-readable", all(s3.get_object(Bucket="bkr", Key=f"e{i}")["Body"].read() == b"enc%d" % i for i in range(3)))
    res("batch-keyrotate-still-sse-s3", s3.head_object(Bucket="bkr", Key="e0").get("ServerSideEncryption") == "AES256")
    open("/tmp/bad.yaml", "w").write("expire:\n  apiVersion: v9\n  bucket: nonexistent-bucket\n")
    rc, out = mc("batch", "start", "w2", "/tmp/bad.yaml")
    res("batch-invalid-job-refused", rc != 0, out)


finish()
