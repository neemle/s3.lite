"""Shared helpers of the feature scenarios (DOS-83): boto3 client, polling, SigV4 raw requests, record helpers."""
import hashlib
import json
import time

import requests
from botocore.auth import SigV4Auth
from botocore.awsrequest import AWSRequest
from botocore.credentials import Credentials
from botocore.exceptions import ClientError

from common import client, pattern, pattern_mp  # noqa: F401

AK, SK = "featroot", "featrootsecret"


def cl(ep, ak=AK, sk=SK):
    return client(ep, ak, sk)


def wait_for(fn, timeout, step=1.0):
    end = time.time() + timeout
    while time.time() < end:
        try:
            r = fn()
            if r:
                return r
        except Exception:
            pass
        time.sleep(step)
    return None


def signed(ep, method, path, query="", body=b"", ak=AK, sk=SK, headers=None, service="s3"):
    url = ep + path + (("?" + query) if query else "")
    h = {"x-amz-content-sha256": hashlib.sha256(body).hexdigest()}
    h.update(headers or {})
    req = AWSRequest(method=method, url=url, data=body, headers=h)
    SigV4Auth(Credentials(ak, sk), service, "us-east-1").add_auth(req)
    return requests.request(method, url, data=body, headers=dict(req.headers), timeout=60)


def put_mp(c, b, k, sizes, **kw):
    u = c.create_multipart_upload(Bucket=b, Key=k, **kw)["UploadId"]
    parts = []
    for i, n in enumerate(sizes, 1):
        e = c.upload_part(Bucket=b, Key=k, UploadId=u, PartNumber=i, Body=pattern_mp(n, i))["ETag"]
        parts.append({"PartNumber": i, "ETag": e})
    c.complete_multipart_upload(Bucket=b, Key=k, UploadId=u, MultipartUpload={"Parts": parts})


def versions(c, b):
    out = []
    for p in c.get_paginator("list_object_versions").paginate(Bucket=b):
        out += [("v", v) for v in p.get("Versions", [])] + [("d", d) for d in p.get("DeleteMarkers", [])]
    return out


def err(e):
    return "ERR %s %s" % (e.response["Error"]["Code"], e.response["ResponseMetadata"]["HTTPStatusCode"])


def dump(path, obj):
    json.dump(obj, open(path, "w", encoding="utf-8"), indent=1, sort_keys=True, default=str)
    print("wrote", path)
