"""Helpers for the multi-pool oracle suite (DOS-83): signed admin API calls against the Go reference and the Rust port."""
import hashlib
import json
import urllib.parse

import requests
from botocore.auth import SigV4Auth
from botocore.awsrequest import AWSRequest
from botocore.credentials import Credentials

from common import ROOT_AK, ROOT_SK, client, log  # noqa: F401


def admin(ep, method, path, query=None, body=b"", ak=ROOT_AK, sk=ROOT_SK, timeout=60):
    """One signed request to /minio/admin/v3<path>; returns the requests.Response (never raises on HTTP errors)."""
    url = ep + "/minio/admin/v3" + path
    if query:
        url += "?" + urllib.parse.urlencode(query, quote_via=urllib.parse.quote)
    if isinstance(body, str):
        body = body.encode()
    req = AWSRequest(method=method, url=url, data=body)
    req.headers["x-amz-content-sha256"] = hashlib.sha256(body).hexdigest()
    SigV4Auth(Credentials(ak, sk), "s3", "us-east-1").add_auth(req)
    return requests.request(method, url, data=body, headers=dict(req.headers), verify=False, timeout=timeout)


def admin_json(ep, method, path, query=None, **kw):
    r = admin(ep, method, path, query, **kw)
    try:
        return r.status_code, r.json()
    except ValueError:
        return r.status_code, r.text
