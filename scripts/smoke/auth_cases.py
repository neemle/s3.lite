"""Authentication and authorization of the S3 surface with stock clients (boto3, requests): IAM users and their policies,
STS temporary credentials with and without a session policy, service accounts, anonymous access through a bucket policy,
presigned URLs (SigV4 and SigV2), SigV2 header requests, a wrong secret, an unknown and a disabled key, clock skew, and
virtual-host style requests (only when the server runs with S3LITE_DOMAIN=<S3_DOMAIN>). Users, policies and service accounts
are made through the admin REST API (`/api/v1`). Env: EP, AK, SK, optional S3_DOMAIN. Prints PASS/FAIL lines and a SUMMARY."""
import datetime as dt
import email.header, hashlib, hmac, json, os, time, types, urllib.parse
import boto3, requests
import botocore.auth
from botocore.auth import SigV4Auth
from botocore.awsrequest import AWSRequest
from botocore.config import Config
from botocore.credentials import Credentials
from botocore.exceptions import ClientError

EP, AK, SK = os.environ["EP"], os.environ["AK"], os.environ["SK"]
DOMAIN = os.environ.get("S3_DOMAIN", "")
P = F = 0
B = "platauth-" + str(int(time.time()))
BOB, BOB_SK = "plat-bob", "platbob-secret1"
READ_ONLY = {"Version": "2012-10-17", "Statement": [
    {"Effect": "Allow", "Action": ["s3:GetObject"], "Resource": [f"arn:aws:s3:::{B}/*"]},
    {"Effect": "Allow", "Action": ["s3:ListBucket"], "Resource": [f"arn:aws:s3:::{B}"]}]}


def res(name, cond, why=""):
    global P, F
    if cond:
        P += 1
        print("PASS", name, flush=True)
    else:
        F += 1
        print("FAIL", name, "::", str(why)[:300].replace("\n", " "), flush=True)


def s3(ak=AK, sk=SK, token=None, sig="s3v4"):
    cfg = Config(signature_version=sig, retries={"max_attempts": 1}, s3={"addressing_style": "path"},
                 request_checksum_calculation="when_required", response_checksum_validation="when_required")
    return boto3.client("s3", endpoint_url=EP, aws_access_key_id=ak, aws_secret_access_key=sk, aws_session_token=token,
                        region_name="us-east-1", config=cfg)


def outcome(fn):
    """(http status, S3 error code) of a client call; (200, "") when it succeeded."""
    try:
        fn()
        return 200, ""
    except ClientError as e:
        return e.response["ResponseMetadata"]["HTTPStatusCode"], e.response["Error"].get("Code", "")


def denied(name, fn, code=None):
    status, got = outcome(fn)
    res(name, status in (400, 403) and (code is None or got == code), (status, got))


def admin(method, path, body=b""):
    if not isinstance(body, bytes):
        body = json.dumps(body).encode()
    req = AWSRequest(method=method, url=EP + "/api/v1" + path, data=body, headers={"x-amz-content-sha256": hashlib.sha256(body).hexdigest()})
    SigV4Auth(Credentials(AK, SK), "s3", "us-east-1").add_auth(req)
    return requests.request(method, req.url, headers=dict(req.headers), data=body, timeout=60)


def setup():
    root = s3()
    root.create_bucket(Bucket=B)
    root.put_object(Bucket=B, Key="a/obj", Body=b"hello")
    root.put_object(Bucket=B, Key="pub/obj", Body=b"public")
    r = admin("PUT", f"/users/{BOB}", {"secretKey": BOB_SK, "status": "enabled"})
    res("setup/user", r.status_code == 200, (r.status_code, r.text))
    res("setup/policy", admin("PUT", "/policies/plat-ro", READ_ONLY).status_code == 200)
    r = admin("POST", "/policy-mappings/attach", {"policies": ["plat-ro"], "user": BOB})
    res("setup/attach", r.status_code == 200, (r.status_code, r.text))


def iam_user():
    bob = s3(BOB, BOB_SK)
    res("user/get-allowed", bob.get_object(Bucket=B, Key="a/obj")["Body"].read() == b"hello")
    res("user/list-allowed", bob.list_objects_v2(Bucket=B)["KeyCount"] == 2)
    denied("user/put-denied", lambda: bob.put_object(Bucket=B, Key="a/new", Body=b"x"), "AccessDenied")
    denied("user/delete-denied", lambda: bob.delete_object(Bucket=B, Key="a/obj"), "AccessDenied")
    names = [b["Name"] for b in bob.list_buckets()["Buckets"]]
    res("user/list-buckets-filtered", names == [B], names)  # only the buckets the user may list
    denied("user/create-bucket-denied", lambda: bob.create_bucket(Bucket=B + "-bob"), "AccessDenied")
    denied("user/wrong-secret", lambda: s3(BOB, "not-the-secret-1").get_object(Bucket=B, Key="a/obj"), "SignatureDoesNotMatch")
    denied("user/unknown-key", lambda: s3("plat-nobody", "whatever-secret1").get_object(Bucket=B, Key="a/obj"), "InvalidAccessKeyId")
    res("user/disable", admin("PUT", f"/users/{BOB}/status?status=disabled").status_code == 200)
    denied("user/disabled", lambda: bob.get_object(Bucket=B, Key="a/obj"))
    res("user/enable", admin("PUT", f"/users/{BOB}/status?status=enabled").status_code == 200)
    res("user/enabled-again", bob.get_object(Bucket=B, Key="a/obj")["Body"].read() == b"hello")


def sts_credentials():
    sts = boto3.client("sts", endpoint_url=EP, aws_access_key_id=AK, aws_secret_access_key=SK, region_name="us-east-1")
    c = sts.assume_role(RoleArn="arn:aws:iam::123456789012:role/plat", RoleSessionName="plat", DurationSeconds=900,
                        Policy=json.dumps(READ_ONLY))["Credentials"]
    tmp = s3(c["AccessKeyId"], c["SecretAccessKey"], c["SessionToken"])
    res("sts/get-allowed", tmp.get_object(Bucket=B, Key="a/obj")["Body"].read() == b"hello")
    denied("sts/session-policy-denies-put", lambda: tmp.put_object(Bucket=B, Key="a/sts", Body=b"x"), "AccessDenied")
    denied("sts/no-token", lambda: s3(c["AccessKeyId"], c["SecretAccessKey"]).get_object(Bucket=B, Key="a/obj"))
    denied("sts/wrong-token", lambda: s3(c["AccessKeyId"], c["SecretAccessKey"], "not-a-token").get_object(Bucket=B, Key="a/obj"))
    url = tmp.generate_presigned_url("get_object", Params={"Bucket": B, "Key": "a/obj"}, ExpiresIn=60)
    r = requests.get(url)
    res("sts/presigned-get", r.status_code == 200 and r.content == b"hello", (r.status_code, r.text))
    plain = s3(c["AccessKeyId"], c["SecretAccessKey"]).generate_presigned_url("get_object", Params={"Bucket": B, "Key": "a/obj"}, ExpiresIn=60)
    res("sts/presigned-without-token", requests.get(plain).status_code in (400, 403))


def service_account():
    r = admin("PUT", "/service-accounts", {"targetUser": BOB, "accessKey": "platsvckey1", "secretKey": "platsvc-secret1", "name": "plat"})
    res("svcacct/add", r.status_code == 200, (r.status_code, r.text))
    svc = s3("platsvckey1", "platsvc-secret1")
    res("svcacct/get-allowed", svc.get_object(Bucket=B, Key="a/obj")["Body"].read() == b"hello")
    denied("svcacct/put-denied-like-parent", lambda: svc.put_object(Bucket=B, Key="a/svc", Body=b"x"), "AccessDenied")
    denied("svcacct/wrong-secret", lambda: s3("platsvckey1", "not-the-secret-1").get_object(Bucket=B, Key="a/obj"), "SignatureDoesNotMatch")
    res("svcacct/delete", admin("DELETE", "/service-accounts/platsvckey1").status_code == 200)
    denied("svcacct/deleted", lambda: svc.get_object(Bucket=B, Key="a/obj"), "InvalidAccessKeyId")


def anonymous():
    root = s3()
    url = f"{EP}/{B}"
    denied_status = lambda r: r.status_code == 403  # noqa: E731
    res("anon/no-policy-get", denied_status(requests.get(f"{url}/pub/obj")), requests.get(f"{url}/pub/obj").status_code)
    policy = {"Version": "2012-10-17", "Statement": [{"Effect": "Allow", "Principal": "*", "Action": ["s3:GetObject"], "Resource": [f"arn:aws:s3:::{B}/pub/*"]}]}
    root.put_bucket_policy(Bucket=B, Policy=json.dumps(policy))
    r = requests.get(f"{url}/pub/obj")
    res("anon/policy-get-allowed", r.status_code == 200 and r.content == b"public", (r.status_code, r.text))
    res("anon/head-allowed", requests.head(f"{url}/pub/obj").status_code == 200)
    res("anon/other-prefix-denied", denied_status(requests.get(f"{url}/a/obj")))
    res("anon/put-denied", denied_status(requests.put(f"{url}/pub/anon", data=b"x")))
    res("anon/list-denied", denied_status(requests.get(f"{url}?list-type=2")))
    res("anon/list-buckets-denied", denied_status(requests.get(EP + "/")))
    policy["Statement"][0]["Action"] = ["s3:GetObject", "s3:ListBucket"]
    policy["Statement"][0]["Resource"] = [f"arn:aws:s3:::{B}/pub/*", f"arn:aws:s3:::{B}"]
    root.put_bucket_policy(Bucket=B, Policy=json.dumps(policy))
    r = requests.get(f"{url}?list-type=2&prefix=pub/")
    res("anon/list-allowed", r.status_code == 200 and "<Key>pub/obj</Key>" in r.text, (r.status_code, r.text[:200]))
    root.delete_bucket_policy(Bucket=B)
    res("anon/policy-removed", denied_status(requests.get(f"{url}/pub/obj")))


def presigned_v4():
    root = s3()
    url = root.generate_presigned_url("get_object", Params={"Bucket": B, "Key": "a/obj"}, ExpiresIn=60)
    res("presigned-v4/get", requests.get(url).content == b"hello")
    wrong_method = requests.put(url, data=b"x")
    res("presigned-v4/wrong-method", wrong_method.status_code == 403, wrong_method.status_code)
    other_key = url.replace("a/obj", "a/other").replace("a%2Fobj", "a%2Fother")
    res("presigned-v4/other-key", requests.get(other_key).status_code == 403)
    short = root.generate_presigned_url("get_object", Params={"Bucket": B, "Key": "a/obj"}, ExpiresIn=1)
    time.sleep(2.5)
    r = requests.get(short)
    res("presigned-v4/expired", r.status_code == 403 and "<Code>AccessDenied</Code>" in r.text, (r.status_code, r.text[:200]))


def sigv2():
    v2 = s3(sig="s3")
    res("sigv2/get", v2.get_object(Bucket=B, Key="a/obj")["Body"].read() == b"hello")
    v2.put_object(Bucket=B, Key="a/v2", Body=b"written with v2")
    res("sigv2/put-get", s3().get_object(Bucket=B, Key="a/v2")["Body"].read() == b"written with v2")
    res("sigv2/head", v2.head_object(Bucket=B, Key="a/obj")["ContentLength"] == 5)
    res("sigv2/delete", v2.delete_object(Bucket=B, Key="a/v2")["ResponseMetadata"]["HTTPStatusCode"] == 204)
    denied("sigv2/wrong-secret", lambda: s3(AK, "not-the-secret-1", sig="s3").get_object(Bucket=B, Key="a/obj"), "SignatureDoesNotMatch")
    url = v2.generate_presigned_url("get_object", Params={"Bucket": B, "Key": "a/obj"}, ExpiresIn=60)
    r = requests.get(url)
    res("sigv2/presigned-get", r.status_code == 200 and r.content == b"hello", (r.status_code, r.text[:200], url))
    tampered = url[:-3] + ("AAA" if not url.endswith("AAA") else "BBB")
    bad = requests.get(tampered)
    res("sigv2/presigned-bad-signature", bad.status_code in (400, 403), (bad.status_code, bad.text[:200]))
    expired = v2.generate_presigned_url("get_object", Params={"Bucket": B, "Key": "a/obj"}, ExpiresIn=-30)
    res("sigv2/presigned-expired", requests.get(expired).status_code == 403)


def clock_skew():
    real = botocore.auth.get_current_datetime

    def behind(remove_tzinfo=True):
        now = dt.datetime.now(dt.timezone.utc) - dt.timedelta(minutes=30)
        return now.replace(tzinfo=None) if remove_tzinfo else now

    botocore.auth.get_current_datetime = behind
    try:
        status, code = outcome(lambda: s3().get_object(Bucket=B, Key="a/obj"))
    finally:
        botocore.auth.get_current_datetime = real
    res("skew/request-30min-behind", status == 403 and code == "RequestTimeTooSkewed", (status, code))
    res("skew/clock-back-to-normal", outcome(lambda: s3().get_object(Bucket=B, Key="a/obj"))[0] == 200)


def region():
    status, code = outcome(lambda: s3().get_object(Bucket=B, Key="a/obj"))
    res("region/default", status == 200, (status, code))
    other = boto3.client("s3", endpoint_url=EP, aws_access_key_id=AK, aws_secret_access_key=SK, region_name="eu-west-3",
                         config=Config(signature_version="s3v4", retries={"max_attempts": 1}, s3={"addressing_style": "path"}))
    res("region/list-buckets-any-region", outcome(lambda: other.list_buckets())[0] == 200)
    res("region/bucket-location-any-region", outcome(lambda: other.get_bucket_location(Bucket=B))[0] == 200)


def virtual_host():
    if not DOMAIN:
        print("SKIP virtual-host (S3_DOMAIN not set)")
        return
    host = f"{B}.{DOMAIN}"
    port = EP.rsplit(":", 1)[-1]
    req = AWSRequest(method="GET", url=f"{EP}/a/obj", headers={"Host": f"{host}:{port}", "x-amz-content-sha256": hashlib.sha256(b"").hexdigest()})
    SigV4Auth(Credentials(AK, SK), "s3", "us-east-1").add_auth(req)
    r = requests.get(f"{EP}/a/obj", headers=dict(req.headers))
    res("vhost/get", r.status_code == 200 and r.content == b"hello", (r.status_code, r.text[:200]))
    req = AWSRequest(method="GET", url=f"{EP}/?list-type=2", headers={"Host": f"{host}:{port}", "x-amz-content-sha256": hashlib.sha256(b"").hexdigest()})
    SigV4Auth(Credentials(AK, SK), "s3", "us-east-1").add_auth(req)
    r = requests.get(f"{EP}/?list-type=2", headers=dict(req.headers))
    res("vhost/list", r.status_code == 200 and "<Key>a/obj</Key>" in r.text, (r.status_code, r.text[:200]))


def error_documents():
    r = requests.get(f"{EP}/{B}/missing-key", headers={})
    res("errdoc/anonymous-403-has-request-id", r.status_code == 403 and "<RequestId>" in r.text and r.headers.get("x-amz-request-id"), (r.status_code, r.text[:300]))
    stamp = dt.datetime.now(dt.timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    auth = (f"AWS4-HMAC-SHA256 Credential=plat-nobody/{stamp[:8]}/us-east-1/s3/aws4_request, "
            "SignedHeaders=host;x-amz-content-sha256;x-amz-date, Signature=" + "0" * 64)
    r = requests.get(f"{EP}/{B}/a/obj", headers={"Authorization": auth, "x-amz-date": stamp, "x-amz-content-sha256": hashlib.sha256(b"").hexdigest()})
    res("errdoc/unknown-key-request-id", r.status_code == 403 and "<Code>InvalidAccessKeyId</Code>" in r.text and "<RequestId>" in r.text
        and bool(r.headers.get("x-amz-request-id")), (r.status_code, r.text[:300]))


def reply_headers():
    r = requests.get(f"{EP}/{B}/a/obj", headers=signed_get(f"/{B}/a/obj"))
    h = {k.lower(): v for k, v in r.headers.items()}
    res("headers/security", h.get("x-content-type-options") == "nosniff" and "max-age" in h.get("strict-transport-security", "")
        and h.get("x-xss-protection", "").startswith("1"), h)
    res("headers/request-id", bool(h.get("x-amz-request-id")), h)
    other = requests.get(f"{EP}/{B}/a/obj", headers=signed_get(f"/{B}/a/obj"))
    res("headers/request-id-differs", other.headers.get("x-amz-request-id") != r.headers.get("x-amz-request-id"))
    res("headers/server", bool(h.get("server")), h)
    err = requests.get(f"{EP}/{B}/a/obj")
    res("headers/error-has-security-headers", err.status_code == 403 and err.headers.get("x-content-type-options") == "nosniff", err.headers)


def signed_get(path, query=""):
    req = AWSRequest(method="GET", url=EP + path + query, headers={"x-amz-content-sha256": hashlib.sha256(b"").hexdigest()})
    SigV4Auth(Credentials(AK, SK), "s3", "us-east-1").add_auth(req)
    return dict(req.headers)


def cors():
    root = s3()
    origin = "https://app.example.com"
    rules = {"CORSRules": [{"AllowedOrigins": [origin], "AllowedMethods": ["GET", "PUT"], "AllowedHeaders": ["*"],
                            "ExposeHeaders": ["x-amz-request-id"], "MaxAgeSeconds": 600}]}
    root.put_bucket_cors(Bucket=B, CORSConfiguration=rules)
    pre = requests.options(f"{EP}/{B}/a/obj", headers={"Origin": origin, "Access-Control-Request-Method": "PUT", "Access-Control-Request-Headers": "x-amz-meta-a"})
    res("cors/preflight-allowed", pre.status_code == 200 and pre.headers.get("access-control-allow-origin") == origin
        and pre.headers.get("access-control-max-age") == "600" and "PUT" in pre.headers.get("access-control-allow-methods", ""), (pre.status_code, pre.headers))
    bad_origin = requests.options(f"{EP}/{B}/a/obj", headers={"Origin": "https://evil.example.com", "Access-Control-Request-Method": "PUT"})
    res("cors/preflight-origin-refused", bad_origin.status_code == 403 and "access-control-allow-origin" not in bad_origin.headers, (bad_origin.status_code, bad_origin.headers))
    bad_method = requests.options(f"{EP}/{B}/a/obj", headers={"Origin": origin, "Access-Control-Request-Method": "DELETE"})
    res("cors/preflight-method-refused", bad_method.status_code == 403, bad_method.status_code)
    h = signed_get(f"/{B}/a/obj")
    h["Origin"] = origin
    got = requests.get(f"{EP}/{B}/a/obj", headers=h)
    res("cors/actual-request-headers", got.status_code == 200 and got.headers.get("access-control-allow-origin") == origin
        and got.headers.get("access-control-expose-headers") == "x-amz-request-id" and "origin" in got.headers.get("vary", "").lower(), (got.status_code, got.headers))
    h["Origin"] = "https://evil.example.com"
    got = requests.get(f"{EP}/{B}/a/obj", headers=h)
    res("cors/actual-request-other-origin", got.status_code == 200 and "access-control-allow-origin" not in got.headers, got.headers)
    root.delete_bucket_cors(Bucket=B)
    pre = requests.options(f"{EP}/{B}/a/obj", headers={"Origin": origin, "Access-Control-Request-Method": "GET"})
    res("cors/global-preflight", pre.status_code in (200, 204) and pre.headers.get("access-control-allow-origin") in (origin, "*"), (pre.status_code, pre.headers))
    h["Origin"] = origin
    got = requests.get(f"{EP}/{B}/a/obj", headers=h)
    res("cors/global-actual", got.status_code == 200 and got.headers.get("access-control-allow-origin") in (origin, "*"), got.headers)


def limits():
    root = s3()
    longest = "/".join(["k" * 100] * 10)[:1024]  # 1009 characters, no path component over 255
    status, code = outcome(lambda: root.put_object(Bucket=B, Key=longest + "k" * 20, Body=b"x"))
    res("limits/key-too-long", status == 400 and code == "KeyTooLongError", (status, code))
    status, code = outcome(lambda: root.put_object(Bucket=B, Key=longest, Body=b"x"))
    res("limits/key-near-limit-ok", status == 200, (status, code))
    root.delete_object(Bucket=B, Key=longest)
    status, code = outcome(lambda: root.create_bucket(Bucket="Not_A_Valid_Bucket"))
    res("limits/bucket-name", status == 400 and code == "InvalidBucketName", (status, code))
    status, code = outcome(lambda: root.put_object(Bucket=B, Key="meta", Body=b"x", Metadata={"big": "v" * 3000}))
    res("limits/metadata-too-large", status == 400 and code == "MetadataTooLarge", (status, code))
    status, code = outcome(lambda: root.get_object(Bucket=B, Key="a/../a/obj"))
    res("limits/bad-path-component", status in (400, 403, 404), (status, code))
    two = requests.get(f"{EP}/{B}/a/obj?X-Amz-Algorithm=AWS4-HMAC-SHA256&X-Amz-Credential=x", headers=signed_get(f"/{B}/a/obj"))
    res("limits/two-authentication-types", two.status_code == 400 and "<Code>InvalidRequest</Code>" in two.text, (two.status_code, two.text[:200]))


def signed_request(method, path, query="", body=b"", headers=None):
    """A request with a hand made SigV4 signature (header values are bytes: botocore signs str values only and encodes them
    as UTF-8, which cannot express a user metadata value that is not UTF-8). The payload hash is the one of the body."""
    host = urllib.parse.urlparse(EP).netloc
    now = dt.datetime.now(dt.timezone.utc)
    amz_date, day = now.strftime("%Y%m%dT%H%M%SZ"), now.strftime("%Y%m%d")
    payload_hash = hashlib.sha256(body).hexdigest()
    values = {"host": host.encode(), "x-amz-content-sha256": payload_hash.encode(), "x-amz-date": amz_date.encode()}
    values.update({name.lower(): value for name, value in (headers or {}).items()})
    names = sorted(values)
    canonical = (method.encode() + b"\n" + path.encode() + b"\n" + query.encode() + b"\n"
                 + b"".join(name.encode() + b":" + values[name].strip() + b"\n" for name in names) + b"\n"
                 + ";".join(names).encode() + b"\n" + payload_hash.encode())
    scope = f"{day}/us-east-1/s3/aws4_request"
    to_sign = "\n".join(["AWS4-HMAC-SHA256", amz_date, scope, hashlib.sha256(canonical).hexdigest()])
    key = ("AWS4" + SK).encode()
    for part in (day, "us-east-1", "s3", "aws4_request"):
        key = hmac.new(key, part.encode(), hashlib.sha256).digest()
    signature = hmac.new(key, to_sign.encode(), hashlib.sha256).hexdigest()
    values["authorization"] = f"AWS4-HMAC-SHA256 Credential={AK}/{scope}, SignedHeaders={';'.join(names)}, Signature={signature}".encode()
    del values["host"]
    return requests.request(method, EP + path + ("?" + query if query else ""), data=body, headers=values, timeout=60)


def user_metadata_that_is_not_utf8():
    """A signed PUT with raw bytes in an x-amz-meta header is accepted as by the Go server (200); the value comes back as the
    RFC 2047 encoded word of the bytes (as the Go server answers it)."""
    raw = b"\xff\xfe\xe9\x80ab"
    r = signed_request("PUT", f"/{B}/binmeta", body=b"bin", headers={"x-amz-meta-bin": raw, "x-amz-meta-utf": "héllo".encode()})
    res("binmeta/put", r.status_code == 200, (r.status_code, r.text))
    got = s3().head_object(Bucket=B, Key="binmeta")["Metadata"]
    decoded = email.header.decode_header(got.get("bin", ""))
    res("binmeta/bytes-round-trip", bool(decoded) and decoded[0][0] == raw, got)
    res("binmeta/utf8-neighbour-kept", str(email.header.make_header(email.header.decode_header(got.get("utf", "")))) == "héllo", got)
    # the signature covers the bytes: the same signature over other bytes does not verify
    good = signed_request("PUT", f"/{B}/binmeta2", body=b"x", headers={"x-amz-meta-bin": raw})
    res("binmeta/second-put", good.status_code == 200, (good.status_code, good.text))
    sent = {name: good.request.headers[name] for name in ("authorization", "x-amz-date", "x-amz-content-sha256")}
    bad = requests.put(f"{EP}/{B}/binmeta3", data=b"x", headers={**sent, "x-amz-meta-bin": b"\xff\xfe\xe9\x81ab"}, timeout=60)
    res("binmeta/other-bytes-fail-the-signature", bad.status_code == 403, (bad.status_code, bad.text))


def versioning_with_excluded_prefixes():
    """The prefixes a bucket keeps out of versioning (an extension of the server) are kept: PUT then GET ?versioning."""
    bucket = B + "-xv"
    s3().create_bucket(Bucket=bucket)
    document = (b"<VersioningConfiguration><Status>Enabled</Status><ExcludeFolders>true</ExcludeFolders>"
                b"<ExcludedPrefixes><Prefix>tmp/</Prefix></ExcludedPrefixes><ExcludedPrefixes><Prefix>cache/</Prefix></ExcludedPrefixes>"
                b"</VersioningConfiguration>")
    r = signed_request("PUT", f"/{bucket}", "versioning=", document)
    res("versioning/put-with-excluded-prefixes", r.status_code == 200, (r.status_code, r.text))
    r = signed_request("GET", f"/{bucket}", "versioning=")
    want = ["<Status>Enabled</Status>", "<ExcludeFolders>true</ExcludeFolders>", "<ExcludedPrefixes><Prefix>tmp/</Prefix></ExcludedPrefixes>",
            "<ExcludedPrefixes><Prefix>cache/</Prefix></ExcludedPrefixes>"]
    res("versioning/get-keeps-excluded-prefixes", r.status_code == 200 and all(part in r.text for part in want), r.text)
    s3().delete_bucket(Bucket=bucket)


def cleanup():
    root = s3()
    for o in root.list_objects_v2(Bucket=B).get("Contents", []):
        root.delete_object(Bucket=B, Key=o["Key"])
    root.delete_bucket(Bucket=B)
    res("cleanup/user", admin("DELETE", f"/users/{BOB}").status_code == 200)
    res("cleanup/policy", admin("DELETE", "/policies/plat-ro").status_code == 200)


for part in (setup, iam_user, sts_credentials, service_account, anonymous, presigned_v4, sigv2, clock_skew, region, virtual_host,
             error_documents, reply_headers, cors, limits, user_metadata_that_is_not_utf8, versioning_with_excluded_prefixes, cleanup):
    try:
        part()
    except Exception as e:  # a crash is a failure of the part, the others still run
        res(part.__name__ + "/crash", False, repr(e))
print("SUMMARY pass=%d fail=%d" % (P, F))
