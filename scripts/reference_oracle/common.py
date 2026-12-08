"""Shared boto3 helpers for the Go/Rust oracle scripts (run inside a python container, see gen_go_oracle.sh)."""
import datetime
import hashlib
import hmac
import sys
import urllib.parse

import boto3
import requests
import urllib3
from botocore.config import Config

urllib3.disable_warnings()

ROOT_AK = "oracleroot"
ROOT_SK = "oraclerootsecret"


def client(endpoint, ak=ROOT_AK, sk=ROOT_SK):
    return boto3.client(
        "s3", endpoint_url=endpoint, aws_access_key_id=ak, aws_secret_access_key=sk, region_name="us-east-1",
        verify=False, config=Config(signature_version="s3v4", retries={"max_attempts": 1}, s3={"addressing_style": "path"},
                                    request_checksum_calculation="when_required", response_checksum_validation="when_required"),
    )


def pattern(n, seed=0):
    """Deterministic compressible-but-not-trivial payload."""
    block = bytes((i * 7 + seed) % 251 for i in range(4096))
    return (block * (n // 4096 + 1))[:n]


def pattern_mp(n, seed=0):
    """Multipart payload: 70 KB of incompressible bytes (exercises Reed-Solomon decode / bitrot) followed by zeros, so
    that 10 MiB objects keep the committed fixtures small."""
    head = hashlib.shake_256(b"oracle-%d" % seed).digest(min(n, 70000))
    return head + bytes(n - len(head))


def put_raw(endpoint, bucket, key, body, headers, ak=ROOT_AK, sk=ROOT_SK, region="us-east-1"):
    """PUT object with a hand-made SigV4 signature so that header values can be arbitrary bytes (botocore only signs
    str values and encodes them as UTF-8, which cannot express non-UTF-8 user metadata)."""
    host = urllib.parse.urlparse(endpoint).netloc
    now = datetime.datetime.now(datetime.timezone.utc)
    amz_date, day = now.strftime("%Y%m%dT%H%M%SZ"), now.strftime("%Y%m%d")
    path = "/" + bucket + "/" + urllib.parse.quote(key, safe="/~")
    payload_hash = hashlib.sha256(body).hexdigest()
    hdrs = {"host": host.encode(), "x-amz-content-sha256": payload_hash.encode(), "x-amz-date": amz_date.encode()}
    for k, v in headers.items():
        hdrs[k.lower()] = v if isinstance(v, bytes) else v.encode()
    names = sorted(hdrs)
    nl = b"\n"
    canon = (b"PUT" + nl + path.encode() + nl + nl + b"".join(n.encode() + b":" + hdrs[n].strip() + nl for n in names) + nl
             + ";".join(names).encode() + nl + payload_hash.encode())
    scope = "%s/%s/s3/aws4_request" % (day, region)
    sts = "\n".join(["AWS4-HMAC-SHA256", amz_date, scope, hashlib.sha256(canon).hexdigest()])

    def hm(k, m):
        return hmac.new(k, m.encode(), hashlib.sha256).digest()

    kk = hm(hm(hm(hm(("AWS4" + sk).encode(), day), region), "s3"), "aws4_request")
    sig = hmac.new(kk, sts.encode(), hashlib.sha256).hexdigest()
    hdrs["authorization"] = ("AWS4-HMAC-SHA256 Credential=%s/%s, SignedHeaders=%s, Signature=%s" % (ak, scope, ";".join(names), sig)).encode()
    del hdrs["host"]
    return requests.put(endpoint + path, data=body, headers=hdrs, verify=False)


def log(*a):
    print(*a, file=sys.stderr, flush=True)


def sha(b):
    return hashlib.sha256(b).hexdigest()
