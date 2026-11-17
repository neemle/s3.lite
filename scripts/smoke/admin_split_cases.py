"""The management APIs (admin, KMS) on a listener of their own (--admin-address): they answer there and not on the S3
listener, S3 is not served on the admin listener, health/metrics and STS stay on the S3 listener. Env: EP (S3), EP_ADMIN, AK, SK."""
import hashlib, os, sys
import requests
from botocore.auth import SigV4Auth
from botocore.awsrequest import AWSRequest
from botocore.credentials import Credentials

EP, EPA, AK, SK = os.environ["EP"], os.environ["EP_ADMIN"], os.environ["AK"], os.environ["SK"]
P = F = 0


def res(name, cond, why=""):
    global P, F
    if cond:
        P += 1
        print("PASS", name, flush=True)
    else:
        F += 1
        print("FAIL", name, "::", str(why)[:300].replace("\n", " "), flush=True)


def signed(ep, method, path):
    req = AWSRequest(method=method, url=ep + path, data=b"", headers={"x-amz-content-sha256": hashlib.sha256(b"").hexdigest()})
    SigV4Auth(Credentials(AK, SK), "s3", "us-east-1").add_auth(req)
    return requests.request(method, ep + path, headers=dict(req.headers), timeout=60)


r = signed(EPA, "GET", "/minio/admin/v3/info")
res("admin-info-on-admin-listener", r.status_code == 200 and "mode" in r.text, f"{r.status_code} {r.text[:120]}")
r = signed(EPA, "GET", "/minio/kms/v1/status")
res("kms-status-on-admin-listener", r.status_code == 200, f"{r.status_code} {r.text[:120]}")
r = signed(EP, "GET", "/minio/admin/v3/info")
res("admin-info-not-on-s3-listener", r.status_code != 200, r.status_code)
r = signed(EPA, "GET", "/")
res("s3-not-on-admin-listener", r.status_code == 404, f"{r.status_code} {r.text[:120]}")
res("health-on-s3-listener", requests.get(EP + "/minio/health/live", timeout=10).status_code == 200)
import boto3
sts = boto3.client("sts", endpoint_url=EP, aws_access_key_id=AK, aws_secret_access_key=SK, region_name="us-east-1")
try:
    c = sts.assume_role(RoleArn="arn:aws:iam::123456789012:role/smoke", RoleSessionName="smoke", DurationSeconds=900)["Credentials"]
    res("sts-on-s3-listener", bool(c["SessionToken"]))
except Exception as e:
    res("sts-on-s3-listener", False, e)
print(f"SUMMARY pass={P} fail={F}")
sys.exit(1 if F else 0)
