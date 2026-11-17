"""The audit log of the S3 surface: the server posts one audit entry per request to a webhook receiver (w2_hook.py); this
makes requests with boto3 and checks the entries (API name, bucket, object, status, bytes, request id, access key, client)
for successful requests, a client error and a refused signature. Env: EP, AK, SK, AUDIT_EP. Prints PASS/FAIL and a SUMMARY."""
import json, os, time
import boto3, requests
from botocore.config import Config
from botocore.exceptions import ClientError

EP, AK, SK, AUDIT = os.environ["EP"], os.environ["AK"], os.environ["SK"], os.environ["AUDIT_EP"]
P = F = 0
B = "platwatch-" + str(int(time.time()))
BODY = os.urandom(1000)


def res(name, cond, why=""):
    global P, F
    if cond:
        P += 1
        print("PASS", name, flush=True)
    else:
        F += 1
        print("FAIL", name, "::", str(why)[:300].replace("\n", " "), flush=True)


def client(sk=SK):
    cfg = Config(signature_version="s3v4", retries={"max_attempts": 1}, s3={"addressing_style": "path"},
                 request_checksum_calculation="when_required", response_checksum_validation="when_required")
    return boto3.client("s3", endpoint_url=EP, aws_access_key_id=AK, aws_secret_access_key=sk, region_name="us-east-1", config=cfg)


def request_id(fn):
    """The request id of a call (answered or failed) and the status."""
    try:
        r = fn()
        return r["ResponseMetadata"]["HTTPHeaders"]["x-amz-request-id"], r["ResponseMetadata"]["HTTPStatusCode"]
    except ClientError as e:
        return e.response["ResponseMetadata"]["HTTPHeaders"]["x-amz-request-id"], e.response["ResponseMetadata"]["HTTPStatusCode"]


def events():
    for _ in range(20):  # the target sends in the background
        got = requests.get(AUDIT + "/events", timeout=10).json()
        if got:
            return got
        time.sleep(0.5)
    return []


def entries_by_request():
    time.sleep(3)
    by_id = {}
    for e in events():
        for item in (e if isinstance(e, list) else [e]):
            by_id[item.get("requestID", "")] = item
    return by_id


def main():
    s3 = client()
    requests.delete(AUDIT + "/events", timeout=10)
    calls = {
        "PutBucket": request_id(lambda: s3.create_bucket(Bucket=B)),
        "PutObject": request_id(lambda: s3.put_object(Bucket=B, Key="dir/k1", Body=BODY)),
        "GetObject": request_id(lambda: s3.get_object(Bucket=B, Key="dir/k1")),
        "HeadObject": request_id(lambda: s3.head_object(Bucket=B, Key="dir/k1")),
        "ListObjectsV2": request_id(lambda: s3.list_objects_v2(Bucket=B, Prefix="dir/")),
        "DeleteObject": request_id(lambda: s3.delete_object(Bucket=B, Key="dir/k1")),
    }
    missing = request_id(lambda: s3.get_object(Bucket=B, Key="dir/nothing"))
    wrong = request_id(lambda: client("not-the-secret-1").get_object(Bucket=B, Key="dir/k1"))
    # drain the body of GetObject through the helper client of the call above: its tx is the object size
    by_id = entries_by_request()
    for api, (rid, status) in calls.items():
        entry = by_id.get(rid)
        res(f"audit/{api}/entry", entry is not None, f"request {rid} has no audit entry ({len(by_id)} entries)")
        if entry is None:
            continue
        a = entry.get("api", {})
        res(f"audit/{api}/name", a.get("name") == api, a)
        res(f"audit/{api}/status", a.get("statusCode") == status, (a.get("statusCode"), status))
        res(f"audit/{api}/bucket", a.get("bucket") == B, a)
        res(f"audit/{api}/access-key", entry.get("accessKey") == AK, entry.get("accessKey"))
        res(f"audit/{api}/client", "Boto3" in entry.get("userAgent", ""), entry.get("userAgent"))
        res(f"audit/{api}/response-request-id", entry.get("responseHeader", {}).get("X-Amz-Request-Id") == rid, entry.get("responseHeader"))
    put, get = by_id.get(calls["PutObject"][0], {}), by_id.get(calls["GetObject"][0], {})
    res("audit/PutObject/object-and-rx", put.get("api", {}).get("object") == "dir/k1" and put.get("api", {}).get("rx") == len(BODY), put.get("api"))
    res("audit/GetObject/tx", get.get("api", {}).get("tx", 0) >= len(BODY), get.get("api"))
    res("audit/trigger", get.get("trigger") == "incoming", get.get("trigger"))
    miss = by_id.get(missing[0], {})
    res("audit/missing-key-404", miss.get("api", {}).get("statusCode") == 404 and miss.get("api", {}).get("name") == "GetObject", miss.get("api"))
    refused = by_id.get(wrong[0], {})
    res("audit/refused-signature-403", refused.get("api", {}).get("statusCode") == 403, refused.get("api"))
    s3.delete_bucket(Bucket=B)


try:
    main()
except Exception as e:  # a crash is a failure, the summary still prints
    res("crash", False, repr(e))
print("SUMMARY pass=%d fail=%d" % (P, F))
