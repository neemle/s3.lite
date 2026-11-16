"""Erasure/distributed data checks around a wiped drive. Args: prepare | after-wipe | read-only. Env: EP, AK, SK.
prepare: write objects of several sizes (inline, single part, multipart) and a manifest of their sha256.
after-wipe: read every object back (one drive of the set lost its content), write new ones, run the admin heal API, re-read.
read-only: read every object back (used through another node of a distributed set)."""
import hashlib, json, os, sys, time
import boto3, requests
from botocore.auth import SigV4Auth
from botocore.awsrequest import AWSRequest
from botocore.config import Config
from botocore.credentials import Credentials
from botocore.exceptions import ClientError

EP, AK, SK = os.environ["EP"], os.environ["AK"], os.environ["SK"]
B = "heal-b"
s3 = boto3.client("s3", endpoint_url=EP, aws_access_key_id=AK, aws_secret_access_key=SK, region_name="us-east-1",
                  config=Config(s3={"addressing_style": "path"}, retries={"max_attempts": 1},
                                request_checksum_calculation="when_required", response_checksum_validation="when_required"))
fails = 0
passes = 0


def res(name, cond, why=""):
    global fails, passes
    if cond:
        passes += 1
        print("PASS", name, flush=True)
    else:
        fails += 1
        print("FAIL", name, "::", str(why)[:300], flush=True)


def verify_all(tag):
    man = json.loads(s3.get_object(Bucket=B, Key="manifest.json")["Body"].read())
    for key, want in man.items():
        try:
            got = hashlib.sha256(s3.get_object(Bucket=B, Key=key)["Body"].read()).hexdigest()
            res(f"{tag}-read-{key}", got == want, got)
        except Exception as e:  # noqa: BLE001
            res(f"{tag}-read-{key}", False, e)
    lst = [o["Key"] for pg in s3.get_paginator("list_objects_v2").paginate(Bucket=B) for o in pg.get("Contents", [])]
    res(f"{tag}-list", set(man) <= set(lst), set(man) - set(lst))


def put_set(prefix, man):
    for name, size in [("tiny", 10), ("inline", 100_000), ("single", 3 * 1024 * 1024), ("big", 17 * 1024 * 1024)]:
        data = os.urandom(size)
        key = f"{prefix}/{name}"
        s3.put_object(Bucket=B, Key=key, Body=data)
        man[key] = hashlib.sha256(data).hexdigest()
    parts, data = [], b""
    u = s3.create_multipart_upload(Bucket=B, Key=f"{prefix}/mp")["UploadId"]
    for i in (1, 2):
        p = os.urandom(5 * 1024 * 1024 + i)
        data += p
        parts.append({"PartNumber": i, "ETag": s3.upload_part(Bucket=B, Key=f"{prefix}/mp", UploadId=u, PartNumber=i, Body=p)["ETag"]})
    s3.complete_multipart_upload(Bucket=B, Key=f"{prefix}/mp", UploadId=u, MultipartUpload={"Parts": parts})
    man[f"{prefix}/mp"] = hashlib.sha256(data).hexdigest()


def admin(method, path, body=b""):
    req = AWSRequest(method=method, url=EP + path, data=body, headers={"x-amz-content-sha256": hashlib.sha256(body).hexdigest()})
    SigV4Auth(Credentials(AK, SK), "s3", "us-east-1").add_auth(req)
    return requests.request(method, EP + path, headers=dict(req.headers), data=body, timeout=120)


mode = sys.argv[1]
if mode == "prepare":
    try:
        s3.create_bucket(Bucket=B)
    except ClientError:
        pass
    man = {}
    put_set("a", man)
    s3.put_object(Bucket=B, Key="manifest.json", Body=json.dumps(man).encode())
    verify_all("prepare")
elif mode == "after-wipe":
    verify_all("wiped")
    man = json.loads(s3.get_object(Bucket=B, Key="manifest.json")["Body"].read())
    put_set("b", man)
    s3.put_object(Bucket=B, Key="manifest.json", Body=json.dumps(man).encode())
    verify_all("wiped-after-put")
elif mode == "heal":
    # `mc admin heal` of the whole deployment first (heals the format of a replaced drive), then the bucket
    for path in ("/minio/admin/v3/heal/", f"/minio/admin/v3/heal/{B}"):
        r = admin("POST", path, json.dumps({"recursive": True, "dryRun": False, "remove": False, "scanMode": 2}).encode())
        print("heal", path, r.status_code, r.text[:200], flush=True)
        res(f"admin-heal-accepted {path}", r.status_code == 200, r.text)
        try:
            token = r.json().get("clientToken")
        except Exception:  # noqa: BLE001
            token = None
        for _ in range(60 if token else 0):
            time.sleep(2)
            q = admin("POST", f"{path}?clientToken={token}", b"")
            if q.status_code != 200 or '"Summary":"finished"' in q.text or '"Summary":"stopped"' in q.text:
                print("heal status:", q.status_code, q.text[:200], flush=True)
                break
    verify_all("healed")
elif mode == "read-only":
    verify_all("remote")
print(f"SUMMARY pass={passes} fail={fails}")
sys.exit(1 if fails else 0)
