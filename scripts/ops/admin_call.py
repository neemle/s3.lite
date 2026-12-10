"""Signed (SigV4, service s3) admin API call: admin_call.py <base-url> <access> <secret> <METHOD> <path+query> [--wait-ready]
Used for `service restart` / `service stop` parity checks (POST <admin path>?action=restart)."""
import os, sys, time, requests, urllib3
from botocore.auth import SigV4Auth
from botocore.awsrequest import AWSRequest
from botocore.credentials import Credentials
urllib3.disable_warnings()

base, ak, sk, method, path = sys.argv[1:6]
url = base + path
req = AWSRequest(method=method, url=url, data=b"", headers={"x-amz-content-sha256": "UNSIGNED-PAYLOAD"})
SigV4Auth(Credentials(ak, sk), "s3", "us-east-1").add_auth(req)
r = requests.request(method, url, headers=dict(req.headers), verify=False, timeout=60)
print(r.status_code, r.text[:200])
if "--wait-ready" in sys.argv:
    t0 = time.time()
    for _ in range(180):
        try:
            if requests.get(base + os.environ.get("HEALTH_PREFIX", "/s3lite") + "/health/ready", verify=False, timeout=2).status_code == 200:
                print(f"ready again after {time.time()-t0:.1f}s"); break
        except Exception:
            pass
        time.sleep(1)
    else:
        print("NOT ready again"); sys.exit(1)
