"""Users, groups, policies, service accounts, quota, stored configuration, a remote tier and a replication target, through
either admin API: the original one (driven by its command line client) or this server's REST (/api/v1). dump() answers in
one shape for both, so two observations can be compared."""
import hashlib
import json
import subprocess
import urllib.parse

import requests
from botocore.auth import SigV4Auth
from botocore.awsrequest import AWSRequest
from botocore.credentials import Credentials

CONFIG_KEYS = {"scanner": ["speed", "alert_excess_versions"], "api": ["stale_uploads_expiry"], "storage_class": ["rrs"]}


def subsystems(ctx):
    """storage_class exists only on an erasure set"""
    return [s for s in CONFIG_KEYS if s != "storage_class" or ctx.drives > 1]


def doc(actions, resource):
    return {"Version": "2012-10-17", "Statement": [{"Effect": "Allow", "Action": actions, "Resource": [resource]}]}


def norm_policy(d):
    def as_list(x):
        return sorted(x) if isinstance(x, list) else [x]

    return sorted((s.get("Effect"), tuple(as_list(s.get("Action", []))), tuple(as_list(s.get("Resource", []))))
                  for s in (d or {}).get("Statement", []))


def names(csv):
    return sorted(x for x in (csv or "").split(",") if x)


def failure(e):
    """one shape for both adapters: only "not there" has to compare equal across them"""
    text = str(e)
    return "not found" if "does not exist" in text or "not found" in text else "error: %s" % text[:200]


class Client:
    """the original admin API through its command line client"""

    def __init__(self, binary, endpoint):
        self.binary, self.endpoint = binary, endpoint
        self.run("alias", "set", "s", endpoint, "bedroot", "bedrootsecret1")

    def run(self, *args, timeout=60):
        p = subprocess.run([self.binary, "--insecure", "--json", *args], capture_output=True, text=True, timeout=timeout)
        lines = []
        for line in p.stdout.splitlines():
            try:
                lines.append(json.loads(line))
            except ValueError:
                pass
        for o in lines:
            if o.get("status") == "error":
                err = o.get("error", {})
                cause = err.get("cause", {})
                raise RuntimeError("%s: %s" % (err.get("message"), cause.get("message")))
        if p.returncode != 0:
            raise RuntimeError("client exit %d: %s" % (p.returncode, (p.stderr or p.stdout)[:200]))
        return lines

    def one(self, *args):
        out = self.run(*args)
        return out[0] if out else {}

    def user_add(self, name, secret):
        self.run("admin", "user", "add", "s", name, secret)

    def user_status(self, name, on):
        self.run("admin", "user", "enable" if on else "disable", "s", name)

    def user_remove(self, name):
        self.run("admin", "user", "remove", "s", name)

    def policy_set(self, name, d):
        path = "/tmp/policy-%s.json" % name
        json.dump(d, open(path, "w"))
        self.run("admin", "policy", "create", "s", name, path)

    def attach(self, policy, user=None, group=None):
        self.run("admin", "policy", "attach", "s", policy, *(("--user", user) if user else ("--group", group)))

    def group_add(self, group, *members):
        self.run("admin", "group", "add", "s", group, *members)

    def group_remove(self, group, *members):
        self.run("admin", "group", "rm", "s", group, *members)

    def group_status(self, group, on):
        self.run("admin", "group", "enable" if on else "disable", "s", group)

    def svc_add(self, parent, ak, sk, policy=None):
        extra = []
        if policy:
            json.dump(policy, open("/tmp/svc-policy.json", "w"))
            extra = ["--policy", "/tmp/svc-policy.json"]
        self.run("admin", "user", "svcacct", "add", "s", parent, "--access-key", ak, "--secret-key", sk, *extra)

    def svc_remove(self, ak):
        self.run("admin", "user", "svcacct", "rm", "s", ak)

    def quota_set(self, bucket, size):
        self.run("quota", "set", "s/" + bucket, "--size", str(size))

    def config_set(self, subsystem, **kv):
        self.run("admin", "config", "set", "s", subsystem, *("%s=%s" % i for i in kv.items()))

    def tier_add(self, name, endpoint, ak, sk, bucket):
        self.run("ilm", "tier", "add", "s3", "s", name, "--endpoint", endpoint, "--access-key", ak, "--secret-key", sk,
                 "--bucket", bucket, "--region", "us-east-1")

    def tier_edit(self, name, ak, sk):
        self.run("ilm", "tier", "update", "s", name, "--access-key", ak, "--secret-key", sk)

    def replication_add(self, s3, bucket, host, ak, sk, target):
        self.run("replicate", "add", "s/" + bucket, "--remote-bucket", "https://%s:%s@%s/%s" % (ak, sk, host, target), "--priority", "1")

    def dump(self, ctx):
        def safe(fn):
            try:
                return fn()
            except Exception as e:  # noqa: BLE001
                return failure(e)

        def user(n):
            o = self.one("admin", "user", "info", "s", n)
            return [o.get("userStatus"), names(o.get("policyName"))]

        def group(n):
            o = self.one("admin", "group", "info", "s", n)
            return [o.get("groupStatus"), sorted(o.get("members") or []), names(o.get("groupPolicy"))]

        def svc(n):
            o = self.one("admin", "user", "svcacct", "info", "s", n)
            return [o.get("parentUser"), o.get("accountStatus")]

        def config(sub):
            o = self.one("admin", "config", "get", "s", sub)
            kv = {}
            for c in o.get("config", []):
                kv.update({e["key"]: e.get("value") for e in c.get("kv", [])})
            return {k: kv.get(k) for k in CONFIG_KEYS[sub]}

        try:  # one probe first: without it a server whose IAM never loads costs a timeout per question
            self.run("admin", "user", "list", "s", timeout=30)
        except Exception as e:  # noqa: BLE001
            return {"unavailable": str(e)[:200]}
        return {
            "users": safe(lambda: {o["accessKey"]: None for o in self.run("admin", "user", "list", "s") if "accessKey" in o}),
            "user": {n: safe(lambda: user(n)) for n in sorted(ctx.users)},
            "group": {n: safe(lambda: group(n)) for n in sorted(ctx.groups)},
            "policy": {n: safe(lambda: norm_policy(self.one("admin", "policy", "info", "s", n)["policyInfo"]["Policy"]))
                       for n in sorted(ctx.policies)},
            "svc": {n: safe(lambda: svc(n)) for n in sorted(ctx.svcs)},
            "quota": {b: safe(lambda: self.one("quota", "info", "s/" + b).get("quota")) for b in sorted(ctx.quotas)},
            "config": {s: safe(lambda: config(s)) for s in subsystems(ctx)},
            "tiers": safe(lambda: sorted(t["Name"] for t in self.one("ilm", "tier", "ls", "s").get("tiers") or [])),
        }


class Rest:
    """this server's admin REST: SigV4 signed, plain JSON"""

    def __init__(self, endpoint):
        self.endpoint = endpoint

    def call(self, method, path, body=b""):
        if not isinstance(body, bytes):
            body = json.dumps(body).encode()
        url = self.endpoint + "/api/v1" + path
        req = AWSRequest(method=method, url=url, data=body, headers={"x-amz-content-sha256": hashlib.sha256(body).hexdigest()})
        SigV4Auth(Credentials("bedroot", "bedrootsecret1"), "s3", "us-east-1").add_auth(req)
        r = requests.request(method, url, headers=dict(req.headers), data=body, timeout=90, verify=False)
        if r.status_code >= 300:
            print("  %s %s: HTTP %d %s" % (method, path, r.status_code, r.text[:1500]), flush=True)
            raise RuntimeError("%s %s: HTTP %d %s" % (method, path, r.status_code, r.text[:200]))
        return r

    def user_add(self, name, secret):
        self.call("PUT", "/users/" + name, {"secretKey": secret, "status": "enabled"})

    def user_status(self, name, on):
        self.call("PUT", "/users/%s/status?status=%s" % (name, "enabled" if on else "disabled"))

    def user_remove(self, name):
        self.call("DELETE", "/users/" + name)

    def policy_set(self, name, d):
        self.call("PUT", "/policies/" + name, d)

    def attach(self, policy, user=None, group=None):
        self.call("POST", "/policy-mappings/attach", {"policies": [policy], "user": user} if user else {"policies": [policy], "group": group})

    def group_add(self, group, *members):
        self.call("PUT", "/groups/%s/members" % group, {"group": group, "members": list(members), "isRemove": False})

    def group_remove(self, group, *members):
        self.call("PUT", "/groups/%s/members" % group, {"group": group, "members": list(members), "isRemove": True})

    def group_status(self, group, on):
        self.call("PUT", "/groups/%s/status?status=%s" % (group, "enabled" if on else "disabled"))

    def svc_add(self, parent, ak, sk, policy=None):
        req = {"targetUser": parent, "accessKey": ak, "secretKey": sk}
        if policy:
            req["policy"] = policy
        self.call("PUT", "/service-accounts", req)

    def svc_remove(self, ak):
        self.call("DELETE", "/service-accounts/" + ak)

    def quota_set(self, bucket, size):
        self.call("PUT", "/buckets/%s/quota" % bucket, {"quota": size, "size": size, "quotatype": "hard"})

    def config_set(self, subsystem, **kv):
        self.call("PUT", "/config/kv", (subsystem + " " + " ".join("%s=%s" % i for i in kv.items())).encode())

    def tier_add(self, name, endpoint, ak, sk, bucket):
        self.call("PUT", "/tiers", {"Version": "v1", "Type": "s3", "Name": name, "S3": {
            "Name": name, "Endpoint": endpoint, "AccessKey": ak, "SecretKey": sk, "Bucket": bucket, "Region": "us-east-1"}})

    def tier_edit(self, name, ak, sk):
        self.call("POST", "/tiers/" + name, {"access": ak, "secret": sk})

    def replication_add(self, s3, bucket, host, ak, sk, target):
        arn = self.call("PUT", "/buckets/%s/replication-targets" % bucket, {
            "sourcebucket": bucket, "endpoint": host, "credentials": {"accessKey": ak, "secretKey": sk},
            "targetbucket": target, "secure": True, "type": "replication", "path": "auto", "api": "s3v4"}).json()
        s3.put_bucket_replication(Bucket=bucket, ReplicationConfiguration={"Role": "", "Rules": [{
            "ID": "r1", "Status": "Enabled", "Priority": 1, "Filter": {"Prefix": ""},
            "DeleteMarkerReplication": {"Status": "Enabled"}, "Destination": {"Bucket": arn}}]})

    def dump(self, ctx):
        def safe(fn):
            try:
                return fn()
            except Exception as e:  # noqa: BLE001
                return failure(e)

        def get(path):
            return self.call("GET", path).json()

        def user(n):
            o = get("/users/" + n)
            return [o.get("status"), names(o.get("policyName"))]

        def group(n):
            o = get("/groups/" + n)
            return [o.get("status"), sorted(o.get("members") or []), names(o.get("policy"))]

        def svc(n):
            o = get("/service-accounts/" + urllib.parse.quote(n))
            return [o.get("parentUser"), o.get("accountStatus")]

        def config(sub):
            line = self.call("GET", "/config/kv?key=" + sub).text
            kv = dict(t.split("=", 1) for t in line.split() if "=" in t)
            return {k: kv.get(k, "").strip('"') for k in CONFIG_KEYS[sub]}

        return {
            "users": safe(lambda: {n: None for n in get("/users")}),
            "user": {n: safe(lambda: user(n)) for n in sorted(ctx.users)},
            "group": {n: safe(lambda: group(n)) for n in sorted(ctx.groups)},
            "policy": {n: safe(lambda: norm_policy(get("/policies/" + n))) for n in sorted(ctx.policies)},
            "svc": {n: safe(lambda: svc(n)) for n in sorted(ctx.svcs)},
            "quota": {b: safe(lambda: get("/buckets/%s/quota" % b).get("quota")) for b in sorted(ctx.quotas)},
            "config": {s: safe(lambda: config(s)) for s in subsystems(ctx)},
            "tiers": safe(lambda: sorted(t.get("S3", {}).get("Name") or t.get("Name") or "" for t in get("/tiers") or [])),
        }
