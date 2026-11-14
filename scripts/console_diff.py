"""Differential test of the console REST API (DOS-83): runs one scenario against the Go console and the Rust console
and compares status code, content type and the normalised JSON body of every call.

usage: console_diff.py <go-console-url> <rust-console-url> [--only substr] [--show-all] [--tgt host:port]
The two servers must be fresh, started with the same root credentials (minioadmin / s3liteadmin123) and the S3 API on
port 9000 of the same host as the console URL's host. --tgt is a third S3 server used as a replication target.
Exit code 1 when a case differs and is not listed in KNOWN."""
import base64, json, re, sys, time
import boto3, requests, urllib3

urllib3.disable_warnings()
ROOT = ("minioadmin", "s3liteadmin123")
TGT = ("tgtadmin", "tgtadmin123")
TIME = re.compile(r"^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(\.\d+)?(Z|[+-]\d\d:\d\d)$")
UUID = re.compile(r"^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$")
VOLATILE = {"uptime", "usedSpace", "availableSpace", "totalSpace", "uuid", "accountAccessKey", "serverEndPoint",
            "deployment_id", "timestamp", "sessionId", "remoteARN", "arn"}

# cases whose difference is understood and accepted: name -> reason
KNOWN = {
    "access-rules-list": "Go builds the rule list from a Go map (unspecified order); Rust lists in statement order",
    "x-session": "Go also grants the s3tables resource permissions (no s3tables API in s3.lite yet)",
    "x-admin-info": "Rust admin info keeps the pre-existing summary shape (usage/buckets/objects counters, parity)",
    "notif-endpoint-add-bad": "server-side webhook probe error text (DNS vs connect) is produced by the server, not the console",
    "bucket-policies": "policy rows reuse the existing /policies shape (no builtin/userCount/groupCount yet)",
}


class Server:
    def __init__(self, name, console, s3_host, tgt):
        self.name, self.base, self.tgt = name, console, tgt
        self.s3 = boto3.client("s3", endpoint_url=f"http://{s3_host}:9000", aws_access_key_id=ROOT[0],
                               aws_secret_access_key=ROOT[1], region_name="us-east-1")
        self.http = requests.Session()
        self.user_http = requests.Session()
        self.ctx = {}

    def login(self):
        r = self.http.post(self.base + "/api/v1/login", json={"accessKey": ROOT[0], "secretKey": ROOT[1]})
        assert r.status_code == 204, (self.name, r.status_code, r.text)

    def call(self, case):
        method, path, body = case["method"], case["path"].format_map(self.ctx), case.get("body")
        if isinstance(body, str):
            body = body.format_map(self.ctx)
        kw = {"json": body} if body is not None and not case.get("raw") else {"data": body}
        if case.get("upload") is not None:
            kw = {"files": {"file": ("config.txt", case["upload"])}}
        sess = self.user_http if case.get("user") else self.http
        return sess.request(method, self.base + "/api/v1" + path, timeout=60, **kw)


def mask(v, ctx, key=""):
    if isinstance(v, dict):
        return {k: mask(x, ctx, k) for k, x in v.items()}
    if isinstance(v, list):
        return [mask(x, ctx, key) for x in v]
    if key in VOLATILE:
        return "<volatile>"
    if isinstance(v, str):
        for k, val in ctx.items():
            if isinstance(val, str) and len(val) > 8 and val in v:
                v = v.replace(val, "<%s>" % k)
        if TIME.match(v):
            return "<time>"
        if UUID.match(v):
            return "<uuid>"
        v = re.sub(r"download-shared-object/[A-Za-z0-9_=-]+", "download-shared-object/<token>", v)
        v = re.sub(r"(selected_files_)\d{8}T\d{6}Z", r"\1<time>", v)
    return v


def shape(v):
    if isinstance(v, dict):
        return {k: shape(x) for k, x in sorted(v.items())}
    if isinstance(v, list):
        return [merge([shape(x) for x in v])] if v else []
    return type(v).__name__ if v is not None else None


def merge(shapes):
    if all(isinstance(s, dict) for s in shapes):
        keys = sorted({k for s in shapes for k in s})
        return {k: merge([s[k] for s in shapes if k in s]) for k in keys}
    return shapes[0]


def render(server, case, r):
    ctype = (r.headers.get("content-type") or "").split(";")[0]
    mode = case.get("mode", "exact")
    out = {"status": r.status_code, "type": ctype}
    if mode == "status":
        return out
    if mode == "zip":
        import io, zipfile
        z = zipfile.ZipFile(io.BytesIO(r.content))
        out["body"] = {n: z.read(n).decode() for n in sorted(z.namelist())}
        return out
    if "json" in ctype:
        try:
            doc = r.json()
        except ValueError:
            doc = {"_raw": r.text[:200]}
        out["body"] = shape(doc) if mode == "shape" else mask(doc, server.ctx)
    elif mode == "text":
        out["body"] = r.text[:200]
    elif mode == "exact":
        out["body"] = mask(r.text[:300], server.ctx) if ctype.startswith("text") else len(r.content) > 0
    for h in case.get("headers", []):
        out["h:" + h] = mask(r.headers.get(h), server.ctx)
    return out


def setup_user(s):
    body = {"accessKey": "alice", "secretKey": "alice-secret-1", "groups": [], "policies": ["readonly"]}
    r = s.http.post(s.base + "/api/v1/users", json=body)
    assert r.status_code == 201, (s.name, r.status_code, r.text)
    r = s.user_http.post(s.base + "/api/v1/login", json={"accessKey": "alice", "secretKey": "alice-secret-1"})
    assert r.status_code == 204, (s.name, r.status_code, r.text)


def setup(s):
    s.s3.create_bucket(Bucket="bk1")
    s.s3.put_object(Bucket="bk1", Key="a/b.txt", Body=b"hello")
    s.s3.put_object(Bucket="bk1", Key="c.txt", Body=b"world")
    s.s3.create_bucket(Bucket="bk2", ObjectLockEnabledForBucket=True)
    s.s3.put_bucket_versioning(Bucket="bk2", VersioningConfiguration={"Status": "Enabled"})
    s.ctx["v1"] = s.s3.put_object(Bucket="bk2", Key="c.txt", Body=b"one")["VersionId"]
    s.ctx["v2"] = s.s3.put_object(Bucket="bk2", Key="c.txt", Body=b"two22")["VersionId"]
    s.s3.put_object(Bucket="bk2", Key="d/e.txt", Body=b"eee")
    s.ctx["tgt"] = s.tgt
    s.ctx["arn"] = ""
    s.ctx["rule"] = ""
    tgt = boto3.client("s3", endpoint_url="http://" + s.tgt, aws_access_key_id=TGT[0], aws_secret_access_key=TGT[1],
                       region_name="us-east-1")
    try:
        tgt.create_bucket(Bucket="dstbucket-" + s.name, ObjectLockEnabledForBucket=True)
        tgt.put_bucket_versioning(Bucket="dstbucket-" + s.name, VersioningConfiguration={"Status": "Enabled"})
    except Exception as e:  # already exists on a re-run
        print("tgt setup:", e)
    s.ctx["dst"] = "dstbucket-" + s.name


def cases():
    C = []

    def add(name, method, path, body=None, **kw):
        C.append(dict(name=name, method=method, path=path, body=body, **kw))

    add("retention-none", "GET", "/buckets/bk1/retention")
    add("retention-missing-bucket", "GET", "/buckets/nosuchbucket/retention")
    add("retention-set", "PUT", "/buckets/bk2/retention", {"mode": "governance", "unit": "days", "validity": 3})
    add("retention-get", "GET", "/buckets/bk2/retention")
    add("retention-set-years", "PUT", "/buckets/bk2/retention", {"mode": "compliance", "unit": "years", "validity": 1})
    add("retention-get2", "GET", "/buckets/bk2/retention")
    add("retention-no-mode", "PUT", "/buckets/bk2/retention", {"unit": "days", "validity": 1})
    add("versioning-get-unversioned", "GET", "/buckets/bk1/versioning")
    add("versioning-enable", "PUT", "/buckets/bk1/versioning", {"enabled": True})
    add("versioning-get", "GET", "/buckets/bk1/versioning")
    add("versioning-exclude", "PUT", "/buckets/bk1/versioning", {"enabled": True, "excludePrefixes": ["tmp/"], "excludeFolders": True})
    add("versioning-get-exclude", "GET", "/buckets/bk1/versioning")
    add("versioning-suspend", "PUT", "/buckets/bk1/versioning", {"enabled": False})
    add("versioning-get-suspended", "GET", "/buckets/bk1/versioning")
    add("versioning-bad-body", "PUT", "/buckets/bk1/versioning", "[1]", raw=True)
    add("bucket-tags-set", "PUT", "/buckets/bk1/tags", {"tags": {"k1": "v1", "k2": "v2"}})
    add("bucket-info-after-tags", "GET", "/buckets/bk1", mode="shape")
    add("bucket-setpolicy-public", "PUT", "/buckets/bk1/set-policy", {"access": "PUBLIC", "definition": ""})
    add("bucket-setpolicy-private", "PUT", "/buckets/bk1/set-policy", {"access": "PRIVATE", "definition": ""})
    add("bucket-setpolicy-noaccess", "PUT", "/buckets/bk1/set-policy", {"definition": ""})
    add("quota-none", "GET", "/buckets/bk1/quota")
    add("quota-set", "PUT", "/buckets/bk1/quota", {"enabled": True, "quota_type": "hard", "amount": 1048576})
    add("quota-get", "GET", "/buckets/bk1/quota")
    add("quota-clear", "PUT", "/buckets/bk1/quota", {"enabled": False, "quota_type": "hard", "amount": 0})
    add("quota-get-cleared", "GET", "/buckets/bk1/quota")
    add("encryption-info-none", "GET", "/buckets/bk1/encryption/info")
    add("encryption-enable", "POST", "/buckets/bk1/encryption/enable", {"encType": "sse-s3"})
    add("encryption-info", "GET", "/buckets/bk1/encryption/info")
    add("encryption-disable", "POST", "/buckets/bk1/encryption/disable")
    add("events-empty", "GET", "/buckets/bk1/events")
    add("events-create-bad-arn", "POST", "/buckets/bk1/events", {"configuration": {"arn": "arn:minio:sqs::x1:webhook", "events": ["put"]}, "ignoreExisting": False})
    add("events-delete-missing", "DELETE", "/buckets/bk1/events/arn:minio:sqs::x1:webhook", {"events": ["put"], "prefix": "", "suffix": ""})
    add("rewind", "GET", "/buckets/bk2/rewind/2099-01-01T00:00:00Z", mode="shape")
    add("rewind-old", "GET", "/buckets/bk2/rewind/2000-01-01T00:00:00Z")
    add("max-share-exp", "GET", "/buckets/max-share-exp")

    # object operations
    add("share-no-version", "GET", "/buckets/bk2/objects/share?prefix=c.txt&expires=1h")
    add("share", "GET", "/buckets/bk2/objects/share?prefix=c.txt&version_id={v2}&expires=1h", mode="shape")
    add("share-default-expiry", "GET", "/buckets/bk2/objects/share?prefix=c.txt&version_id={v2}", mode="shape")
    add("object-tags", "PUT", "/buckets/bk2/objects/tags?prefix=c.txt&version_id={v2}", {"tags": {"a": "b"}})
    add("object-tags-no-version", "PUT", "/buckets/bk2/objects/tags?prefix=c.txt", {"tags": {"a": "b"}})
    add("object-legalhold-on", "PUT", "/buckets/bk2/objects/legalhold?prefix=c.txt&version_id={v2}", {"status": "enabled"})
    add("object-legalhold-off", "PUT", "/buckets/bk2/objects/legalhold?prefix=c.txt&version_id={v2}", {"status": "disabled"})
    add("object-retention", "PUT", "/buckets/bk2/objects/retention?prefix=c.txt&version_id={v1}", {"mode": "governance", "expires": "2099-01-01T00:00:00Z"})
    add("object-retention-delete", "DELETE", "/buckets/bk2/objects/retention?prefix=c.txt&version_id={v1}")
    add("object-restore", "PUT", "/buckets/bk2/objects/restore?prefix=c.txt&version_id={v1}")
    add("object-restore-bad-version", "PUT", "/buckets/bk2/objects/restore?prefix=c.txt&version_id=nosuch")
    add("download-multiple", "POST", "/buckets/bk2/objects/download-multiple", ["c.txt", "d/e.txt"], mode="zip", headers=["Content-Disposition"])
    add("download-multiple-missing", "POST", "/buckets/bk2/objects/download-multiple", ["nosuch.txt"])
    add("download-multiple-bad-body", "POST", "/buckets/bk2/objects/download-multiple", {"objects": ["c.txt"]})
    add("shared-download-bad-link", "GET", "/download-shared-object/aHR0cDovL2V4YW1wbGUvYQ==")

    # remote buckets and replication
    add("remote-list-empty", "GET", "/remote-buckets")
    add("remote-add-short-key", "POST", "/remote-buckets", {"accessKey": "a", "secretKey": "b", "targetURL": "x", "sourceBucket": "bk2", "targetBucket": "t"})
    add("remote-add", "POST", "/remote-buckets", {"accessKey": TGT[0], "secretKey": TGT[1], "targetURL": "http://{tgt}", "sourceBucket": "bk2", "targetBucket": "{dst}", "region": "us-east-1", "syncMode": "async", "bandwidth": 0, "healthCheckPeriod": 60}, subst=True)
    add("remote-list", "GET", "/remote-buckets", save={"arn": "buckets.0.remoteARN"})
    add("remote-details", "GET", "/remote-buckets/bk2")
    add("replication-none", "GET", "/buckets/bk1/replication")
    add("replication-set-multi", "POST", "/buckets-replication", {"bucketsRelation": [{"originBucket": "bk2", "destinationBucket": "{dst}"}], "accessKey": TGT[0], "secretKey": TGT[1], "region": "us-east-1", "targetURL": "http://{tgt}", "syncMode": "async", "bandwidth": 0, "healthCheckPeriod": 60, "prefix": "", "tags": "", "replicateDeleteMarkers": True, "replicateDeletes": True, "replicateExistingObjects": False, "replicateMetadata": True, "priority": 1, "storageClass": ""}, subst=True)
    add("replication-list", "GET", "/buckets/bk2/replication", save={"rule": "rules.0.id"}, mode="shape")
    add("replication-get-rule", "GET", "/buckets/bk2/replication/{rule}", mode="shape")
    add("replication-update-rule", "PUT", "/buckets/bk2/replication/{rule}", {"arn": "{arn}", "ruleState": True, "prefix": "zz/", "tags": "", "priority": 2, "storageClass": "", "replicateDeleteMarkers": True, "replicateDeletes": True, "replicateExistingObjects": False, "replicateMetadata": True}, subst=True)
    add("replication-get-rule-after", "GET", "/buckets/bk2/replication/{rule}", mode="shape")
    add("replication-get-missing", "GET", "/buckets/bk2/replication/nosuch")
    add("replication-delete-rule", "DELETE", "/buckets/bk2/replication/{rule}")
    add("replication-delete-missing", "DELETE", "/buckets/bk2/replication/nosuch")
    add("replication-delete-selected-missing", "DELETE", "/buckets/bk2/delete-selected-replication-rules", {"rules": ["nosuch"]})
    add("replication-delete-all", "DELETE", "/buckets/bk2/delete-all-replication-rules")
    add("remote-delete", "DELETE", "/remote-buckets/bk2/{arn}", subst=True)
    add("remote-delete-bad-arn", "DELETE", "/remote-buckets/bk2/x")
    add("external-buckets", "POST", "/list-external-buckets", {"accessKey": TGT[0], "secretKey": TGT[1], "targetURL": "{tgt}", "useTLS": False, "region": "us-east-1"}, subst=True, mode="shape")
    add("external-buckets-short-key", "POST", "/list-external-buckets", {"accessKey": "a", "secretKey": "b", "targetURL": "x", "useTLS": False})
    add("external-buckets-bad-creds", "POST", "/list-external-buckets", {"accessKey": TGT[0], "secretKey": "wrong-secret", "targetURL": "{tgt}", "useTLS": False}, subst=True)

    # configuration
    add("configs-list", "GET", "/configs", mode="shape")
    add("config-api", "GET", "/configs/api", mode="shape")
    add("config-region", "GET", "/configs/region")
    add("config-unknown", "GET", "/configs/nosuch")
    add("config-set", "PUT", "/configs/api", {"key_values": [{"key": "requests_max", "value": "100"}]})
    add("config-get-after-set", "GET", "/configs/api")
    add("config-set-empty", "PUT", "/configs/api", {"key_values": []})
    add("config-set-bad-key", "PUT", "/configs/api", {"key_values": [{"key": "nosuchkey", "value": "1"}]})
    add("config-reset", "POST", "/configs/api/reset")
    add("config-export", "GET", "/configs/export", mode="shape")
    add("config-import", "POST", "/configs/import", upload="region name=us-east-1\n")
    add("config-import-bad", "POST", "/configs/import", upload="nosuchsubsys a=b\n")
    add("arns", "GET", "/admin/arns")
    add("notif-endpoints", "GET", "/admin/notification_endpoints")
    add("notif-endpoint-add-bad", "POST", "/admin/notification_endpoints", {"account_id": "x1", "properties": {"endpoint": "http://nosuchhost.invalid:1/"}, "service": "webhook"})
    add("nodes", "GET", "/nodes", mode="shape")
    add("widget-bad-id", "GET", "/admin/info/widgets/abc")
    add("widget", "GET", "/admin/info/widgets/66")
    add("logs-search", "GET", "/logs/search?pageSize=5&pageNo=2&order=timeAsc&timeStart=2020&fp=bucket:x")
    add("releases-no-repo", "GET", "/releases")
    add("releases", "GET", "/releases?repo=s3.lite&current=x")
    for k in ("status", "metrics", "apis", "version"):
        add("kms-" + k, "GET", "/kms/" + k)
    add("kms-list-keys", "GET", "/kms/keys")
    add("kms-create-key", "POST", "/kms/keys", {"key": "k1"})
    add("kms-key-status", "GET", "/kms/keys/k1")
    add("inspect", "GET", "/admin/inspect?volume=bk1&file=c.txt&encrypt=false", mode="status", headers=["Content-Disposition", "Content-Type"])

    # identity providers
    add("idp-list-openid", "GET", "/idp/openid")
    add("idp-list-ldap", "GET", "/idp/ldap")
    add("idp-list-bad-type", "GET", "/idp/foo")
    add("idp-get-default", "GET", "/idp/openid/_")
    add("idp-get-missing", "GET", "/idp/openid/nosuch")
    add("idp-create-invalid", "POST", "/idp/openid", {"name": "p1", "input": "client_id=a"})
    add("idp-update-missing", "PUT", "/idp/openid/p1", {"input": "client_id=a2"})
    add("idp-delete-missing", "DELETE", "/idp/openid/p1")
    add("ldap-entities", "POST", "/ldap-entities", {"users": ["a"], "groups": [], "policies": []})

    # access rules
    add("bucket-policies", "GET", "/bucket-policy/bk1", mode="shape")
    add("bucket-users", "GET", "/bucket-users/bk1")
    add("access-rules-none", "GET", "/bucket/bk1/access-rules")
    add("access-rules-set", "PUT", "/bucket/bk1/access-rules", {"prefix": "p/", "access": "readonly"})
    add("access-rules-set2", "PUT", "/bucket/bk1/access-rules", {"prefix": "", "access": "readwrite"})
    add("access-rules-list", "GET", "/bucket/bk1/access-rules")
    add("access-rules-delete", "DELETE", "/bucket/bk1/access-rules", {"prefix": "p/"})
    add("access-rules-list2", "GET", "/bucket/bk1/access-rules")
    add("access-rules-delete2", "DELETE", "/bucket/bk1/access-rules", {"prefix": ""})
    add("login-oauth2", "POST", "/login/oauth2/auth", {"state": "x", "code": "y"})

    # operations that existed before the REST gap closing (regression coverage, shapes only)
    add("x-login-detail", "GET", "/login")
    add("x-session", "GET", "/session", mode="shape")
    add("x-buckets", "GET", "/buckets", mode="shape")
    add("x-bucket-info", "GET", "/buckets/bk2", mode="shape")
    add("x-objects", "GET", "/buckets/bk2/objects", mode="shape")
    add("x-objects-prefix", "GET", "/buckets/bk2/objects?prefix=d/", mode="shape")
    add("x-objects-versions", "GET", "/buckets/bk2/objects?prefix=c.txt&with_versions=true", mode="shape")
    add("x-object-metadata", "GET", "/buckets/bk2/objects/metadata?prefix=c.txt", mode="shape")
    add("x-object-download", "GET", "/buckets/bk2/objects/download?prefix=c.txt", mode="text", headers=["Content-Disposition", "Content-Type"])
    add("x-object-download-missing", "GET", "/buckets/bk2/objects/download?prefix=nosuch", mode="text")
    add("x-object-locking", "GET", "/buckets/bk2/object-locking")
    add("x-make-bucket-bad-body", "POST", "/buckets", {"name": "bk3", "versioning": True})
    add("x-make-bucket-dup", "POST", "/buckets", {"name": "bk1"})
    add("x-delete-bucket-missing", "DELETE", "/buckets/nosuchbucket")
    add("x-users", "GET", "/users", mode="shape")
    add("x-user-info", "GET", "/user/alice", mode="shape")
    add("x-user-missing", "GET", "/user/nosuch")
    add("x-groups", "GET", "/groups", mode="shape")
    add("x-policies", "GET", "/policies", mode="shape")
    add("x-policy-info", "GET", "/policy/readonly", mode="shape")
    add("x-policy-missing", "GET", "/policy/nosuch")
    add("x-service-accounts", "GET", "/service-accounts", mode="shape")
    add("x-admin-info", "GET", "/admin/info", mode="shape")
    add("x-unknown-route", "GET", "/nosuchroute")
    add("x-wrong-method", "DELETE", "/configs")

    # shared link round trip
    add("share-for-download", "GET", "/buckets/bk2/objects/share?prefix=c.txt&version_id={v2}&expires=1h", save={"link": ""}, mode="shape")
    add("shared-download", "GET", "/download-shared-object/{token}", mode="text", headers=["Content-Disposition"])

    # a read-only user: the server (not the console) authorizes every operation with the user's own credentials
    add("user-retention-get", "GET", "/buckets/bk1/retention", user=True)
    add("user-versioning-put", "PUT", "/buckets/bk1/versioning", {"enabled": True}, user=True)
    add("user-tags-put", "PUT", "/buckets/bk1/tags", {"tags": {"a": "b"}}, user=True)
    add("user-configs", "GET", "/configs", user=True)
    add("user-config-set", "PUT", "/configs/api", {"key_values": [{"key": "requests_max", "value": "5"}]}, user=True)
    add("user-kms-status", "GET", "/kms/status", user=True)
    add("user-nodes", "GET", "/nodes", user=True)
    add("user-remote-buckets", "GET", "/remote-buckets", user=True)
    add("user-object-tags", "PUT", "/buckets/bk2/objects/tags?prefix=c.txt&version_id={v2}", {"tags": {"a": "b"}}, user=True)
    add("user-share", "GET", "/buckets/bk2/objects/share?prefix=c.txt&version_id={v2}&expires=1h", user=True, mode="shape")
    add("user-max-share-exp", "GET", "/buckets/max-share-exp", user=True)
    add("user-restart", "POST", "/service/restart", user=True)
    return C


def lookup(doc, path):
    for part in path.split("."):
        doc = doc[int(part)] if part.isdigit() else doc[part]
    return doc


def run(server, only):
    results = {}
    for case in cases():
        if only and only not in case["name"]:
            continue
        case = dict(case)
        if case.pop("subst", False) and isinstance(case["body"], dict):
            case["body"] = json.loads(json.dumps(case["body"]).replace("{tgt}", server.ctx["tgt"]).replace("{dst}", server.ctx["dst"]).replace("{arn}", server.ctx.get("arn", "")).replace("{rule}", server.ctx.get("rule", "")))
        case["path"] = case["path"].replace("{tgt}", server.ctx["tgt"])
        try:
            r = server.call(case)
            results[case["name"]] = render(server, case, r)
            for k, p in case.get("save", {}).items():
                try:
                    server.ctx[k] = lookup(r.json(), p) if p else r.json()
                except Exception:
                    server.ctx[k] = ""
            if isinstance(server.ctx.get("link"), str) and "/" in server.ctx["link"]:
                server.ctx["token"] = server.ctx["link"].rsplit("/", 1)[1]
        except Exception as e:
            results[case["name"]] = {"error": type(e).__name__ + ": " + str(e)[:120]}
    return results


def main():
    args = sys.argv[1:]
    go_url, rust_url = args[0], args[1]
    only = args[args.index("--only") + 1] if "--only" in args else ""
    tgt = args[args.index("--tgt") + 1] if "--tgt" in args else "console2-tgt:9000"
    host = lambda u: re.sub(r"^https?://([^:/]+).*$", r"\1", u)
    go, rs = Server("go", go_url, host(go_url), tgt), Server("rust", rust_url, host(rust_url), tgt)
    for s in (go, rs):
        s.login()
        setup(s)
        setup_user(s)
    a, b = run(go, only), run(rs, only)
    bad = 0
    for name in a:
        if a[name] == b.get(name):
            if "--show-all" in args:
                print("same ", name, json.dumps(a[name])[:200])
            continue
        known = KNOWN.get(name)
        bad += 0 if known else 1
        print(("KNOWN " if known else "DIFF  ") + name + (" (" + known + ")" if known else ""))
        print("   go  :", json.dumps(a[name], sort_keys=True)[:700])
        print("   rust:", json.dumps(b.get(name), sort_keys=True)[:700])
    print("cases: %d, differing: %d" % (len(a), bad))
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
