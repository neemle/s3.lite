"""S3 client, payloads and the recording of every operation a phase performs."""
import base64
import hashlib

import boto3
import crc32c
import urllib3
from botocore.config import Config
from botocore.exceptions import ClientError

urllib3.disable_warnings()
MIB = 1024 * 1024
SSEC_KEY = b"0123456789abcdef0123456789abcdef"
SSEC_KEY2 = b"fedcba9876543210fedcba9876543210"


def client(endpoint, ak="bedroot", sk="bedrootsecret1", token=None, service="s3"):
    return boto3.client(
        service, endpoint_url=endpoint, aws_access_key_id=ak, aws_secret_access_key=sk, aws_session_token=token,
        region_name="us-east-1", verify=False,
        config=Config(signature_version="s3v4", retries={"max_attempts": 1}, s3={"addressing_style": "path"},
                      connect_timeout=5, read_timeout=120,
                      request_checksum_calculation="when_required", response_checksum_validation="when_required"))


def crc32c_b64(data):
    return base64.b64encode(crc32c.crc32c(data).to_bytes(4, "big")).decode()


def crc64nvme_b64(data):
    """CRC-64/NVME (reflected polynomial 0x9a6c9329ac4bc9b5), small payloads only"""
    crc = 0xffffffffffffffff
    for byte in data:
        crc ^= byte
        for _ in range(8):
            crc = (crc >> 1) ^ (0x9a6c9329ac4bc9b5 if crc & 1 else 0)
    return base64.b64encode((crc ^ 0xffffffffffffffff).to_bytes(8, "big")).decode()


def ssec(key=SSEC_KEY):
    return {"SSECustomerAlgorithm": "AES256", "SSECustomerKey": key}


def ssec_of(name):
    """the customer key an object needs, derived from its name"""
    if "ssec2" in name:
        return ssec(SSEC_KEY2)
    return ssec() if "ssec" in name else {}


def noise(n, seed):
    """incompressible bytes in the first 70 KiB (exercises Reed-Solomon and bitrot), zeros after"""
    head = hashlib.shake_256(b"bed-%d" % seed).digest(min(n, 70000))
    return head + bytes(n - len(head))


def text(n, seed):
    """compressible text, different at every offset so that a wrong range is seen"""
    lines = (b"%08d seed %d the quick brown fox jumps over the lazy dog\n" % (i, seed) for i in range(n // 50 + 2))
    return b"".join(lines)[:n]


def error_of(e):
    if isinstance(e, ClientError):
        return "%s/%s" % (e.response.get("Error", {}).get("Code"), e.response["ResponseMetadata"]["HTTPStatusCode"])
    return "%s: %s" % (type(e).__name__, str(e)[:160])


class Ops:
    """runs operations and remembers the outcome of each, so a refusal is a finding and not a crash of the bed"""

    def __init__(self):
        self.results = {}

    def __call__(self, label, fn, *a, **kw):
        try:
            out = fn(*a, **kw)
        except Exception as e:  # noqa: BLE001
            self.results[label] = error_of(e)
            return None
        self.results[label] = "ok"
        return out

    def failed(self):
        return {k: v for k, v in self.results.items() if v != "ok"}


def start_upload(op, c, label, bucket, key, parts=1, size=5 * MIB, make=noise, seed=1, extra=None, partx=None):
    """a multipart upload with `parts` parts uploaded and left open; returns the record a later server continues from"""
    r = op(label + "/create", c.create_multipart_upload, Bucket=bucket, Key=key, **(extra or {}))
    if r is None:
        return None
    up = {"bucket": bucket, "key": key, "id": r["UploadId"], "partx": partx or {}, "parts": [], "make": make, "seed": seed}
    for _ in range(parts):
        add_part(op, c, label, up, size)
    return up


def add_part(op, c, label, up, size):
    n = len(up["parts"]) + 1
    data = up["make"](size, up["seed"] + n)
    sums = {"ChecksumCRC32C": crc32c_b64(data)} if up.get("crc") else {}
    r = op("%s/part%d" % (label, n), c.upload_part, Bucket=up["bucket"], Key=up["key"], UploadId=up["id"], PartNumber=n,
           Body=data, **sums, **up["partx"])
    if r is not None:
        up["parts"].append(dict({"PartNumber": n, "ETag": r["ETag"]}, **sums))


def complete(op, c, label, up):
    return op(label + "/complete", c.complete_multipart_upload, Bucket=up["bucket"], Key=up["key"], UploadId=up["id"],
              MultipartUpload={"Parts": up["parts"]})
