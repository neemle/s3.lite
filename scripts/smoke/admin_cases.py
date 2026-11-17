"""Admin REST smoke (signed with the root credentials): server info, health, metrics, and the admin API surface that needs no
encrypted body. User, policy, group, tier, quota and other admin operations are exercised by the wave 2 scenarios (w2lib.py). Env: EP, AK, SK."""
import hashlib, os, sys
import requests
from botocore.auth import SigV4Auth
from botocore.awsrequest import AWSRequest
from botocore.credentials import Credentials

EP, AK, SK = os.environ["EP"], os.environ["AK"], os.environ["SK"]
P = F = 0


def res(name, cond, why=""):
    global P, F
    if cond:
        P += 1
        print("PASS", name, flush=True)
    else:
        F += 1
        print("FAIL", name, "::", str(why)[:300].replace("\n", " "), flush=True)


def admin(method, path, body=b"", creds=(AK, SK)):
    req = AWSRequest(method=method, url=EP + path, data=body, headers={"x-amz-content-sha256": hashlib.sha256(body).hexdigest()})
    SigV4Auth(Credentials(*creds), "s3", "us-east-1").add_auth(req)
    return requests.request(method, EP + path, headers=dict(req.headers), data=body, timeout=60)


for name, path in [("info", "/minio/admin/v3/info"), ("storageinfo", "/minio/admin/v3/storageinfo"),
                   ("datausageinfo", "/minio/admin/v3/datausageinfo"), ("list-users", "/minio/admin/v3/list-users"),
                   ("list-canned-policies", "/minio/admin/v3/list-canned-policies"),                    ("config-help", "/minio/admin/v3/help-config-kv?subSys=api&key=")]:
    r = admin("GET", path)
    res(f"admin-{name}", r.status_code == 200, f"{r.status_code} {r.text[:150]}")
r = admin("GET", "/minio/admin/v3/info")
res("admin-info-json", r.status_code == 200 and "servers" in r.json(), r.text[:200])
r = admin("GET", "/minio/admin/v3/info", creds=(AK, "wrong-secret-1234"))
res("admin-wrong-secret-403", r.status_code == 403, r.status_code)
for p in ["/minio/health/live", "/minio/health/ready", "/minio/health/cluster", "/minio/health/cluster/read"]:
    res(f"health-{p.rsplit('/', 1)[-1]}", requests.get(EP + p, timeout=10).status_code == 200, p)
for p in ["/minio/v2/metrics/cluster", "/minio/v2/metrics/node", "/minio/prometheus/metrics"]:
    r = requests.get(EP + p, timeout=10)
    res(f"metrics-unauth-{p.rsplit('/', 1)[-1]}", r.status_code in (200, 403), r.status_code)
# typed IAM errors must keep their API code (a flattened copy turned them into 500 InternalError)
for name, method, path, code in [("no-such-user", "GET", "/minio/admin/v3/user-info?accessKey=nosuchuser", "XMinioAdminNoSuchUser"),
                                 ("no-such-policy", "GET", "/minio/admin/v3/info-canned-policy?name=nosuchpolicy", "XMinioAdminNoSuchPolicy"),
                                 ("no-such-group", "GET", "/minio/admin/v3/group?group=nosuchgroup", "XMinioAdminNoSuchGroup")]:
    r = admin(method, path)
    res(f"typed-error-{name}", r.status_code == 404 and code in r.text, f"{r.status_code} {r.text[:160]}")
# the surfaces that are routers of their own: KMS (admin signed), STS AssumeRole (SigV4, form body on the S3 root path), and
# the fallback of a path nothing serves
r = admin("GET", "/minio/kms/v1/status")
res("kms-status", r.status_code == 200, f"{r.status_code} {r.text[:160]}")
r = admin("POST", "/minio/kms/v1/status")
res("kms-wrong-method-405", r.status_code == 405, r.status_code)
r = admin("GET", "/minio/admin/v3/no-such-api")
res("admin-unknown-path-404", r.status_code == 404, r.status_code)
import boto3
sts = boto3.client("sts", endpoint_url=EP, aws_access_key_id=AK, aws_secret_access_key=SK, region_name="us-east-1")
try:
    a = sts.assume_role(RoleArn="arn:aws:iam::123456789012:role/smoke", RoleSessionName="smoke", DurationSeconds=900)
    c = a["Credentials"]
    res("sts-assume-role", bool(c["AccessKeyId"]) and bool(c["SessionToken"]), c)
    tmp = boto3.client("s3", endpoint_url=EP, aws_access_key_id=c["AccessKeyId"], aws_secret_access_key=c["SecretAccessKey"], aws_session_token=c["SessionToken"], region_name="us-east-1")
    res("sts-credentials-work", "Buckets" in tmp.list_buckets())
except Exception as e:
    res("sts-assume-role", False, e)
print(f"SUMMARY pass={P} fail={F}")
sys.exit(1 if F else 0)
