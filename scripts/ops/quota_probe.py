"""Hard-quota enforcement against a volume that carries a Go-written usage summary (.minio.sys/buckets/.usage.json).
usage: quota_probe.py <base-url> <access> <secret> <bucket>
Sets a hard quota of (current size + 1000) bytes and uploads a 4000 byte object: it must be refused with
XMinioAdminBucketQuotaExceeded, as the Go server does, instead of silently succeeding ("quota will not be enforced")."""
import sys, json, boto3, requests, urllib3
from botocore.auth import SigV4Auth
from botocore.awsrequest import AWSRequest
from botocore.credentials import Credentials
from botocore.config import Config
urllib3.disable_warnings()
base, ak, sk, bucket = sys.argv[1:5]
s3 = boto3.client("s3", endpoint_url=base, aws_access_key_id=ak, aws_secret_access_key=sk, region_name="us-east-1", verify=False,
                  config=Config(retries={"max_attempts": 1}, s3={"addressing_style": "path"}))
size = 0
for page in s3.get_paginator("list_objects_v2").paginate(Bucket=bucket):
    size += sum(o["Size"] for o in page.get("Contents", []))
print("bucket", bucket, "listed size", size)
quota = size + 1000
body = json.dumps({"quota": quota, "quotatype": "hard"}).encode()
url = f"{base}/minio/admin/v3/set-bucket-quota?bucket={bucket}"
req = AWSRequest(method="PUT", url=url, data=body, headers={"x-amz-content-sha256": "UNSIGNED-PAYLOAD"})
SigV4Auth(Credentials(ak, sk), "s3", "us-east-1").add_auth(req)
r = requests.put(url, data=body, headers=dict(req.headers), verify=False)
print("set-bucket-quota", r.status_code, r.text[:100])
for n, extra in [("small", 100), ("big", 4000)]:
    try:
        s3.put_object(Bucket=bucket, Key=f"quota-probe-{n}", Body=b"x" * extra)
        print(f"put {extra} bytes: accepted")
    except Exception as e:
        print(f"put {extra} bytes: refused {getattr(e, 'response', {}).get('Error', {}).get('Code', type(e).__name__)}")
