"""Shared helpers of the wave 2 smoke cases (python clients): PASS/FAIL accounting, boto3 clients, signed admin REST calls
(curl --aws-sigv4 through admin.sh, one function per admin operation) and polling. Env: EP, AK, SK (root credentials)."""
import hashlib, json, os, re, subprocess, sys, tempfile, time, traceback, urllib.parse, uuid
import boto3, requests
from botocore.config import Config

EP, AK, SK = os.environ["EP"], os.environ["AK"], os.environ["SK"]
R = {"pass": 0, "fail": 0}
CASES = set(a.replace("-", "_") for a in sys.argv[1:] if not a.startswith("-"))


def res(name, cond, why=""):
    R["pass" if cond else "fail"] += 1
    print("PASS" if cond else "FAIL", name, *([] if cond else ["::", str(why)[:400].replace("\n", " ")]), flush=True)
    return bool(cond)


def case(fn):
    """decorator: run the case now (when selected by argv), a crash is a FAIL line"""
    if CASES and fn.__name__ not in CASES:
        return fn
    print("-- case", fn.__name__, flush=True)
    try:
        fn()
    except Exception as e:  # noqa: BLE001
        res(fn.__name__ + "-crash", False, f"{type(e).__name__}: {e} {traceback.format_exc().splitlines()[-3:]}")
    return fn


def finish():
    print(f"SUMMARY pass={R['pass']} fail={R['fail']}")
    sys.exit(1 if R["fail"] else 0)


def s3client(ep=None, ak=None, sk=None, token=None, attempts=1):
    cfg = Config(signature_version="s3v4", retries={"max_attempts": attempts}, s3={"addressing_style": "path"},
                 request_checksum_calculation="when_required", response_checksum_validation="when_required")
    return boto3.client("s3", endpoint_url=ep or EP, aws_access_key_id=ak or AK, aws_secret_access_key=sk or SK,
                        aws_session_token=token, region_name="us-east-1", config=cfg)


def code_of(e):
    r = getattr(e, "response", {}) or {}
    return (r.get("Error", {}).get("Code"), r.get("ResponseMetadata", {}).get("HTTPStatusCode"))


def fails(fn, *codes):
    """run fn; True when it raised a ClientError whose code or http status is in codes (any error when no codes)"""
    try:
        fn()
    except Exception as e:  # noqa: BLE001
        c = code_of(e)
        return (not codes) or c[0] in codes or c[1] in codes, c
    return False, "no error"


class Resp:
    """what admin() returns: status_code, content (bytes), text, json(), decrypted() for madmin encrypted answers"""
    def __init__(self, status, content):
        self.status_code, self.content = status, content
        self.text = content.decode("utf-8", "replace")

    def json(self):
        return json.loads(self.content)

    def decrypted(self):
        import madmin_enc
        return madmin_enc.decrypt(SK, self.content)


def admin(method, path, body=b"", ep=None, enc=False, ctype=None):
    """One signed admin REST call through admin.sh (curl --aws-sigv4). path may carry a '?query'. enc=True encrypts the body with
    the secret key (madmin EncryptData): one isolated step, used only by the operations marked ENC below."""
    path, _, query = path.partition("?")
    if enc:
        import madmin_enc
        body = madmin_enc.encrypt(SK, body if isinstance(body, bytes) else body.encode())
    with tempfile.TemporaryDirectory() as d:
        args = ["sh", os.path.join(os.path.dirname(os.path.abspath(__file__)), "admin.sh"), method, path, query]
        if body:
            open(f"{d}/body", "wb").write(body if isinstance(body, bytes) else body.encode())
            args.append(f"{d}/body")
        p = subprocess.run(args, capture_output=True, timeout=400, env={**os.environ, "EP": ep or EP, "AK": AK, "SK": SK, "ADMIN_OUT": f"{d}/out", **({"ADMIN_CTYPE": ctype} if ctype else {})})
        st = re.findall(r"HTTP (\d+)", p.stderr.decode("utf-8", "replace"))
        out = open(f"{d}/out", "rb").read() if os.path.exists(f"{d}/out") else b""
        if p.returncode != 0 or not st:
            return Resp(0, (p.stderr or b"curl failed") + out)
        return Resp(int(st[-1]), out)


def _rc(r, out=None):
    """(rc, text) of an admin call: rc 0 for a 2xx answer, else 1 with the status and body as text"""
    ok = 200 <= r.status_code < 300
    return (0 if ok else 1), (out if ok and out is not None else r.text if ok else f"HTTP {r.status_code} {r.text[:300]}").strip()


def q(v):
    return urllib.parse.quote(v, safe="")


# ---- the admin operations the scenarios use, one function each. Paths are the madmin v3 ones served today. ENC marks the bodies or
# ---- answers that madmin encrypts with the secret key; everything else is plain. When /api/v1 replaces a family only these change.
A = "/minio/admin/v3"


def user_add(name, secret, ep=None):  # ENC request
    return _rc(admin("PUT", f"{A}/add-user?accessKey={q(name)}", json.dumps({"secretKey": secret, "status": "enabled"}), ep, enc=True))


def user_status(name, enabled, ep=None):
    return _rc(admin("PUT", f"{A}/set-user-status?accessKey={q(name)}&status={'enabled' if enabled else 'disabled'}", ep=ep))


def user_ls(ep=None):  # ENC answer
    r = admin("GET", f"{A}/list-users", ep=ep)
    return _rc(r, "\n".join(f"{k} {v.get('status', '')}" for k, v in json.loads(r.decrypted()).items()) if r.status_code == 200 else "")


def user_info(name, ep=None):
    return _rc(admin("GET", f"{A}/user-info?accessKey={q(name)}", ep=ep))


def policy_create(name, path, ep=None):
    return _rc(admin("PUT", f"{A}/add-canned-policy?name={q(name)}", open(path, "rb").read(), ep))


def policy_set(name, user, ep=None):  # replaces the mapping of the user (the plain set-policy API; attach is an ENC request)
    return _rc(admin("PUT", f"{A}/set-user-or-group-policy?policyName={q(name)}&userOrGroup={q(user)}&isGroup=false", ep=ep))


def policy_ls(ep=None):
    r = admin("GET", f"{A}/list-canned-policies", ep=ep)
    return _rc(r, "\n".join(r.json()) if r.status_code == 200 else "")


def group_add(group, *members, ep=None):
    return _rc(admin("PUT", f"{A}/update-group-members", json.dumps({"group": group, "members": list(members), "isRemove": False, "groupStatus": "enabled"}), ep))


def group_ls(ep=None):
    return _rc(admin("GET", f"{A}/groups", ep=ep))


def group_info(group, ep=None):
    return _rc(admin("GET", f"{A}/group?group={q(group)}", ep=ep))


def svcacct_add(parent, access, secret, ep=None):  # ENC request and answer
    r = admin("PUT", f"{A}/add-service-account", json.dumps({"targetUser": parent, "accessKey": access, "secretKey": secret}), ep, enc=True)
    return _rc(r, r.decrypted().decode() if r.status_code == 200 else "")


def svcacct_ls(parent, ep=None):  # ENC answer
    r = admin("GET", f"{A}/list-service-accounts?user={q(parent)}", ep=ep)
    return _rc(r, r.decrypted().decode() if r.status_code == 200 else "")


def config_set(line, ep=None):  # e.g. "api stale_uploads_expiry=36h"
    return _rc(admin("PUT", "/api/v1/config/kv", line, ep))


def config_get(subsys, ep=None):
    return _rc(admin("GET", f"/api/v1/config/kv?key={q(subsys)}", ep=ep))


def prometheus_token():
    """the bearer token a prometheus scrape config needs: an HS512 JWT of the root credentials (built client side, no REST call)"""
    import jwt
    tok = jwt.encode({"exp": int(time.time()) + 3600 * 24 * 365, "sub": AK, "iss": "prometheus"}, SK, algorithm="HS512")
    return 0, f"bearer_token: {tok}"


def tier_add_minio(name, endpoint, access, secret, bucket, prefix="", region="", ep=None):
    cfg = {"Version": "v1", "Type": "minio", "Name": name, "MinIO": {"Name": name, "Endpoint": endpoint, "AccessKey": access,
                                                                      "SecretKey": secret, "Bucket": bucket, "Prefix": prefix, "Region": region}}
    return _rc(admin("PUT", "/api/v1/tiers", json.dumps(cfg), ep))


def tier_ls(ep=None):
    return _rc(admin("GET", "/api/v1/tiers", ep=ep))


def tier_verify(name, ep=None):
    return _rc(admin("GET", f"/api/v1/tiers/{q(name)}/verify", ep=ep))


def tier_rm(name, ep=None):
    return _rc(admin("DELETE", f"/api/v1/tiers/{q(name)}", ep=ep))


def quota_set(bucket, size, ep=None):  # size 0 clears
    body = {"quota": size, "size": size, "quotatype": "hard"} if size else {}
    return _rc(admin("PUT", f"{A}/set-bucket-quota?bucket={q(bucket)}", json.dumps(body), ep))


def quota_info(bucket, ep=None):
    return _rc(admin("GET", f"{A}/get-bucket-quota?bucket={q(bucket)}", ep=ep))


def batch_start(yaml_path, ep=None):
    r = admin("POST", "/api/v1/batch/jobs", open(yaml_path, "rb").read(), ep)
    return _rc(r, f"Successfully started '{r.json().get('type')}' job `{r.json().get('id') or r.json().get('jobId')}`" if r.status_code == 200 else "")


def batch_list(ep=None):
    r = admin("GET", "/api/v1/batch/jobs", ep=ep)
    if r.status_code != 200:
        return _rc(r)
    rows = []
    for j in r.json().get("jobs") or []:
        m = (admin("GET", f"/api/v1/batch/jobs/{q(j['id'])}/status", ep=ep).json() or {}).get("LastMetric", {})
        rows.append(f"{j['id']} {j.get('type')} {j.get('user')} {j.get('started')} {'failed' if m.get('failed') else 'complete' if m.get('complete') else 'running'}")
    return 0, "\n".join(rows)


def batch_describe(jid, ep=None):
    return _rc(admin("GET", f"/api/v1/batch/jobs/{q(jid)}", ep=ep))


def heal(bucket, deep=True, ep=None, timeout=300):
    """heal the bucket (recursive, deep scan) and poll it with the client token until it finished"""
    r = admin("POST", f"/api/v1/heal/{bucket}", json.dumps({"recursive": True, "dryRun": False, "remove": False, "scanMode": 2 if deep else 1}), ep)
    if r.status_code != 200:
        return _rc(r)
    token, last, end = r.json().get("clientToken"), r.text, time.time() + timeout
    while token and time.time() < end:
        time.sleep(2)
        s = admin("POST", f"/api/v1/heal/{bucket}?clientToken={token}", ep=ep)
        last = s.text
        if s.status_code != 200 or '"Summary":"finished"' in s.text or '"Summary":"stopped"' in s.text:
            return _rc(s)
    return 1, "heal did not finish: " + last[:300]


def _pool_id(cmdline, ep=None):
    """the index of the pool with this command line argument (the path variable carries the index, `by-id=true`)"""
    r = admin("GET", "/api/v1/pools", ep=ep)
    return next((p["id"] for p in r.json() if p["cmdline"] == cmdline), -1) if r.status_code == 200 else -1


def decom_start(pool, ep=None):
    return _rc(admin("POST", f"/api/v1/pools/{_pool_id(pool, ep)}/decommission?by-id=true", ep=ep))


def _pool_state(p):
    d = p.get("decommissionInfo") or {}
    return ("Failed" if d.get("failed") else "Canceled" if d.get("canceled") else "Complete" if d.get("complete")
            else "Draining" if d and not str(d.get("startTime", "")).startswith("0001") else "Active")


def decom_status(pool=None, ep=None):
    """one row per pool: `id cmdline Active|Draining|Complete|Failed|Canceled` (the one pool when named)"""
    r = admin("GET", f"/api/v1/pools/{_pool_id(pool, ep)}?by-id=true" if pool else "/api/v1/pools", ep=ep)
    if r.status_code != 200:
        return _rc(r)
    return 0, "\n".join(f"{p['id']} {p['cmdline']} {_pool_state(p)}" for p in ([r.json()] if pool else r.json()))


def rebal(action, ep=None):  # start | status | stop
    return _rc(admin({"start": "POST", "status": "GET", "stop": "DELETE"}[action], "/api/v1/rebalance", ep=ep))


def repl_add(src, remote_url, replicate="delete,delete-marker,metadata-sync", ep=None):
    """bucket replication rule: the remote target through the admin API (ENC request, answers the ARN), the rule through the
    standard PutBucketReplication API"""
    u = urllib.parse.urlparse(remote_url)
    tgt = {"sourcebucket": src, "endpoint": f"{u.hostname}:{u.port}" if u.port else u.hostname, "credentials": {"accessKey": u.username, "secretKey": u.password},
           "targetbucket": u.path.strip("/"), "secure": u.scheme == "https", "api": "s3v4", "path": "auto", "type": "replication",
           "region": "", "replicationSync": False, "healthCheckDuration": 60 * 10**9, "disableProxy": False}
    r = admin("PUT", f"{A}/set-remote-target?bucket={q(src)}", json.dumps(tgt), ep, enc=True)
    if r.status_code != 200:
        return _rc(r)
    arn, f = r.json(), set(replicate.split(","))
    on = lambda k: "Enabled" if k in f else "Disabled"  # noqa: E731
    # raw XML (a plain PutBucketReplication document): DeleteReplication, the s3.lite switch for replicating versioned deletes, is not
    # part of the S3 document the S3 surface accepts, so `delete` in `replicate` has no effect: versioned deletes are not replicated, as on AWS
    xml = (f"<ReplicationConfiguration><Role>{arn}</Role><Rule><ID>smoke-{uuid.uuid4().hex[:8]}</ID><Priority>1</Priority><Status>Enabled</Status>"
           f"<DeleteMarkerReplication><Status>{on('delete-marker')}</Status></DeleteMarkerReplication>"
           f"<Destination><Bucket>{arn}</Bucket></Destination><Filter><Prefix></Prefix></Filter>"
           f"<ExistingObjectReplication><Status>{on('existing-objects')}</Status></ExistingObjectReplication>"
           f"<SourceSelectionCriteria><ReplicaModifications><Status>{on('metadata-sync')}</Status></ReplicaModifications></SourceSelectionCriteria>"
           f"</Rule></ReplicationConfiguration>")
    r = admin("PUT", f"/{src}?replication=", xml, ep, ctype="application/xml")
    if r.status_code != 200:
        return _rc(r)
    return 0, f"Replication ARN: {arn}"


def repl_ls(bucket, ep=None):
    """`id status priority destination-url` per rule (the destination resolved through the remote targets of the bucket)"""
    try:
        rules = s3client(ep).get_bucket_replication(Bucket=bucket)["ReplicationConfiguration"]["Rules"]
    except Exception as e:  # noqa: BLE001
        return 1, str(e)
    t = admin("GET", f"{A}/list-remote-targets?bucket={q(bucket)}&type=replication", ep=ep)
    dest = {x["arn"]: f"{'https' if x.get('secure') else 'http'}://{x['endpoint']}/{x['targetbucket']}" for x in (t.json() if t.status_code == 200 else [])}
    return 0, "\n".join(f"{r['ID']} {r['Status']} {r.get('Priority')} {dest.get(r['Destination']['Bucket'], r['Destination']['Bucket'])}" for r in rules)


def repl_resync(bucket, ep=None):
    t = admin("GET", f"{A}/list-remote-targets?bucket={q(bucket)}&type=replication", ep=ep)
    arn = t.json()[0]["arn"] if t.status_code == 200 and t.json() else ""
    return _rc(admin("PUT", f"/{bucket}?replication-reset=&arn={q(arn)}", ep=ep))


def repl_status(bucket, ep=None):
    return _rc(admin("GET", f"/{bucket}?replication-metrics=2", ep=ep))


def site_add(peers, ep=None):  # peers = [(name, endpoint)], the root credentials are the same on all sites
    return _rc(admin("PUT", "/api/v1/site-replication", json.dumps([{"name": n, "endpoints": e, "accessKey": AK, "secretKey": SK} for n, e in peers]), ep))


def site_info(ep=None):
    return _rc(admin("GET", "/api/v1/site-replication", ep=ep))


def site_status(ep=None):
    return _rc(admin("GET", "/api/v1/site-replication/status", ep=ep))


def site_rm_all(ep=None):
    return _rc(admin("DELETE", "/api/v1/site-replication", json.dumps({"requestingDepID": "", "sites": None, "all": True}), ep))


def wait_for(fn, timeout=120, every=2):
    """poll fn() until it returns a truthy value; returns that value or None"""
    end = time.time() + timeout
    while time.time() < end:
        try:
            v = fn()
            if v:
                return v
        except Exception:  # noqa: BLE001
            pass
        time.sleep(every)
    return None


def sha(b):
    return hashlib.sha256(b).hexdigest()
