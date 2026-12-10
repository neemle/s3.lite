"""boto3 scenarios of the live smoke suite: presigned PUT/GET, checksums, tagging, ACL-less POST, odd keys, and the
concurrent stress (8 parallel 10 MiB PUT/GET + multipart + list + delete). Env: EP, AK, SK. Args: [cases...] (default all).
Prints PASS/FAIL lines and a SUMMARY; exit code 1 when anything failed."""
import base64, hashlib, json, os, sys, time, threading, traceback, zlib
from concurrent.futures import ThreadPoolExecutor
import boto3, requests
from botocore.config import Config
from botocore.exceptions import ClientError

EP, AK, SK = os.environ["EP"], os.environ["AK"], os.environ["SK"]
RESULTS = {"pass": 0, "fail": 0}


def client(**extra):
    cfg = Config(signature_version="s3v4", retries={"max_attempts": 1}, s3={"addressing_style": "path"},
                 request_checksum_calculation="when_required", response_checksum_validation="when_required", **extra)
    return boto3.client("s3", endpoint_url=EP, aws_access_key_id=AK, aws_secret_access_key=SK, region_name="us-east-1", config=cfg)


def ok(name):
    RESULTS["pass"] += 1
    print("PASS", name, flush=True)


def bad(name, why):
    RESULTS["fail"] += 1
    print("FAIL", name, "::", str(why)[:300].replace("\n", " "), flush=True)


def case(fn):
    name = fn.__name__
    if CASES and name not in CASES:
        return fn
    try:
        fn()
    except Exception as e:  # noqa: BLE001
        bad(name, f"{type(e).__name__}: {e} {traceback.format_exc().splitlines()[-3:]}")
    return fn


def check(name, cond, why=""):
    ok(name) if cond else bad(name, why)


CASES = set(sys.argv[1:])
s3 = client()
B = "boto-" + str(int(time.time()))
s3.create_bucket(Bucket=B)


@case
def presigned_put_get():
    body = os.urandom(300_000)
    url = s3.generate_presigned_url("put_object", Params={"Bucket": B, "Key": "pre/put"}, ExpiresIn=60)
    r = requests.put(url, data=body)
    check("presigned-put-status", r.status_code == 200, r.text)
    url = s3.generate_presigned_url("get_object", Params={"Bucket": B, "Key": "pre/put"}, ExpiresIn=60)
    r = requests.get(url)
    check("presigned-get-body", r.content == body, f"{r.status_code} {len(r.content)}")
    url = s3.generate_presigned_url("get_object", Params={"Bucket": B, "Key": "pre/put"}, ExpiresIn=1)
    time.sleep(2.5)
    check("presigned-expired-403", requests.get(url).status_code == 403)
    good_url = s3.generate_presigned_url("get_object", Params={"Bucket": B, "Key": "pre/put"}, ExpiresIn=60)
    bad_url = good_url[:-1] + ("0" if good_url[-1] != "0" else "1")  # a well-formed signature that does not match
    check("presigned-bad-sig-403", requests.get(bad_url).status_code == 403)


@case
def presigned_post():
    p = s3.generate_presigned_post(B, "post/${filename}", Conditions=[["content-length-range", 0, 100000]], ExpiresIn=60)
    r = requests.post(p["url"], data=p["fields"], files={"file": ("a.txt", b"hello post")})
    check("presigned-post-status", r.status_code in (200, 204), f"{r.status_code} {r.text}")
    check("presigned-post-body", s3.get_object(Bucket=B, Key="post/a.txt")["Body"].read() == b"hello post")


def post_form(key, fields, files=None, conditions=None, **kw):
    """Signs a POST policy (every field gets an eq condition unless `conditions` is given) and posts the form."""
    conds = conditions if conditions is not None else [{k: v} for k, v in fields.items()]
    p = s3.generate_presigned_post(B, key, Fields=fields, Conditions=conds, ExpiresIn=60)
    return requests.post(p["url"], data=p["fields"], files=files or {"file": ("f.txt", b"form body")}, **kw)


@case
def presigned_post_fields():
    tag = "<Tagging><TagSet><Tag><Key>k</Key><Value>v</Value></Tag></TagSet></Tagging>"
    fields = {"Content-Type": "text/plain", "x-amz-meta-foo": "bar", "success_action_status": "201", "tagging": tag}
    r = post_form("post/fields", fields, conditions=[{k: v} for k, v in fields.items()] + [["content-length-range", 0, 100000]])
    check("post-fields-201", r.status_code == 201 and "<Key>post/fields</Key>" in r.text, f"{r.status_code} {r.text}")
    check("post-fields-headers", r.headers.get("ETag", "").startswith('"') and "Location" in r.headers, dict(r.headers))
    h = s3.head_object(Bucket=B, Key="post/fields")
    check("post-fields-meta", h["ContentType"] == "text/plain" and h["Metadata"].get("foo") == "bar", h)
    check("post-fields-body", s3.get_object(Bucket=B, Key="post/fields")["Body"].read() == b"form body")
    tags = s3.get_object_tagging(Bucket=B, Key="post/fields")["TagSet"]
    check("post-fields-tagging", tags == [{"Key": "k", "Value": "v"}], tags)


@case
def presigned_post_sse():
    key = os.urandom(32)
    kmd5 = base64.b64encode(hashlib.md5(key).digest()).decode()
    fields = {"x-amz-server-side-encryption-customer-algorithm": "AES256",
              "x-amz-server-side-encryption-customer-key": base64.b64encode(key).decode(),
              "x-amz-server-side-encryption-customer-key-MD5": kmd5}
    r = post_form("post/ssec", fields)
    check("post-ssec-needs-tls", r.status_code == 400 and "secure connection" in r.text, f"{r.status_code} {r.text}")
    r = post_form("post/fanout", {"x-s3lite-fanout-list": "{}"})
    check("post-fanout-refused", r.status_code == 501, f"{r.status_code} {r.text}")
    r = post_form("post/sses3", {"x-amz-server-side-encryption": "AES256"})
    check("post-sses3-status", r.status_code == 204, f"{r.status_code} {r.text}")
    s3.copy_object(Bucket=B, Key="post/sses3-plain", CopySource={"Bucket": B, "Key": "post/sses3"})
    check("post-sses3-body", s3.get_object(Bucket=B, Key="post/sses3-plain")["Body"].read() == b"form body")


@case
def presigned_post_redirect_checksum_errors():
    redir = "http://example.invalid/done"
    data = b"checked body"
    sha = base64.b64encode(hashlib.sha256(data).digest()).decode()
    fields = {"success_action_redirect": redir, "x-amz-checksum-sha256": sha}
    r = post_form("post/redir", fields, files={"file": ("f", data)}, allow_redirects=False)
    loc = r.headers.get("Location", "")
    check("post-redirect-303", r.status_code == 303 and loc.startswith(redir) and "key=post%2Fredir" in loc, f"{r.status_code} {loc}")
    r = post_form("post/sum", {"x-amz-checksum-sha256": sha}, files={"file": ("f", data)})
    check("post-checksum-echo", r.status_code == 204 and r.headers.get("x-amz-checksum-sha256") == sha, f"{r.status_code} {dict(r.headers)}")
    r = post_form("post/badsum", {"x-amz-checksum-sha256": sha}, files={"file": ("f", b"other body")})
    check("post-checksum-mismatch-400", r.status_code == 400, f"{r.status_code} {r.text}")
    r = post_form("post/big", {}, files={"file": ("f", b"more than five bytes")}, conditions=[["content-length-range", 0, 5]])
    check("post-too-large-400", r.status_code == 400 and "EntityTooLarge" in r.text, f"{r.status_code} {r.text}")
    r = post_form("post/other", {}, conditions=[["eq", "$key", "post/different"]])
    check("post-key-condition-fails", r.status_code in (400, 403), f"{r.status_code} {r.text}")
    wrong = boto3.client("s3", endpoint_url=EP, aws_access_key_id=AK, aws_secret_access_key=SK + "x", region_name="us-east-1",
                         config=Config(signature_version="s3v4", s3={"addressing_style": "path"}))
    p = wrong.generate_presigned_post(B, "post/sig", ExpiresIn=60)
    r = requests.post(p["url"], data=p["fields"], files={"file": ("f", b"x")})
    check("post-wrong-secret-403", r.status_code == 403, f"{r.status_code} {r.text}")


@case
def checksums():
    data = os.urandom(1_000_000)
    exp = {"SHA256": base64.b64encode(hashlib.sha256(data).digest()).decode(),
           "SHA1": base64.b64encode(hashlib.sha1(data).digest()).decode(),
           "CRC32": base64.b64encode(zlib.crc32(data).to_bytes(4, "big")).decode()}
    for alg, val in exp.items():
        r = s3.put_object(Bucket=B, Key=f"ck/{alg}", Body=data, ChecksumAlgorithm=alg, **{f"Checksum{alg}": val})
        check(f"checksum-{alg}-echo", r.get(f"Checksum{alg}") == val, r)
        h = s3.head_object(Bucket=B, Key=f"ck/{alg}", ChecksumMode="ENABLED")
        check(f"checksum-{alg}-head", h.get(f"Checksum{alg}") == val, h)
    try:
        s3.put_object(Bucket=B, Key="ck/bad", Body=data, ChecksumSHA256=exp["SHA256"][:-4] + "AAAA")
        bad("checksum-mismatch-rejected", "accepted")
    except ClientError as e:
        check("checksum-mismatch-rejected", e.response["ResponseMetadata"]["HTTPStatusCode"] == 400, e)
    try:  # Content-MD5 mismatch
        s3.put_object(Bucket=B, Key="md5/bad", Body=b"abc", ContentMD5=base64.b64encode(b"x" * 16).decode())
        bad("md5-mismatch-rejected", "accepted")
    except ClientError as e:
        check("md5-mismatch-rejected", e.response["Error"]["Code"] in ("BadDigest", "InvalidDigest"), e)
    attrs = s3.get_object_attributes(Bucket=B, Key="ck/SHA256", ObjectAttributes=["ETag", "Checksum", "ObjectSize"])
    check("get-object-attributes", attrs.get("ObjectSize") == 1_000_000, attrs)


@case
def select_object_content():
    csv = "id,name,score\n1,alice,10\n2,bob,20\n3,carol,30\n".encode()
    s3.put_object(Bucket=B, Key="sel/data.csv", Body=csv)
    s3.put_object(Bucket=B, Key="sel/data.json", Body='{"a": 1}\n{"a": 2}\n{"a": 3}\n'.encode())

    def run(key, expr, inp, out, **extra):
        r = s3.select_object_content(Bucket=B, Key=key, Expression=expr, ExpressionType="SQL", InputSerialization=inp,
                                     OutputSerialization=out, **extra)
        recs, stats, progress, end = b"", None, None, False
        for ev in r["Payload"]:
            if "Records" in ev:
                recs += ev["Records"]["Payload"]
            elif "Stats" in ev:
                stats = ev["Stats"]["Details"]
            elif "Progress" in ev:
                progress = ev["Progress"]["Details"]
            elif "End" in ev:
                end = True
        return recs, stats, progress, end

    q = "SELECT s.name FROM S3Object s WHERE CAST(s.score AS INT) > 10"
    recs, stats, _, end = run("sel/data.csv", q, {"CSV": {"FileHeaderInfo": "USE"}}, {"CSV": {}})
    check("select-csv-records", recs.decode().split() == ["bob", "carol"], recs)
    check("select-csv-stats", bool(stats) and stats["BytesScanned"] > 0 and stats["BytesReturned"] == len(recs), stats)
    check("select-csv-end", end)
    recs, _, _, _ = run("sel/data.json", "SELECT s.a FROM S3Object s WHERE s.a >= 2", {"JSON": {"Type": "LINES"}}, {"JSON": {}})
    check("select-json-records", [l.replace(" ", "") for l in recs.decode().split()] == ['{"a":2}', '{"a":3}'], recs)
    recs, _, _, _ = run("sel/data.csv", "SELECT COUNT(*) FROM S3Object", {"CSV": {"FileHeaderInfo": "USE"}}, {"CSV": {}},
                        RequestProgress={"Enabled": True})
    check("select-aggregate", recs.decode().strip() == "3", recs)
    s3.put_object(Bucket=B, Key="sel/sse.csv", Body=csv, ServerSideEncryption="AES256")
    recs, _, _, _ = run("sel/sse.csv", q, {"CSV": {"FileHeaderInfo": "USE"}}, {"CSV": {}})
    check("select-sse-s3", recs.decode().split() == ["bob", "carol"], recs)
    if EP.startswith("https"):  # SSE-C needs TLS
        ckey = os.urandom(32)
        s3.put_object(Bucket=B, Key="sel/ssec.csv", Body=csv, SSECustomerAlgorithm="AES256", SSECustomerKey=ckey)
        sse_c = {"SSECustomerAlgorithm": "AES256", "SSECustomerKey": ckey}
        recs, _, _, _ = run("sel/ssec.csv", q, {"CSV": {"FileHeaderInfo": "USE"}}, {"CSV": {}}, **sse_c)
        check("select-sse-c", recs.decode().split() == ["bob", "carol"], recs)
        try:
            run("sel/ssec.csv", q, {"CSV": {"FileHeaderInfo": "USE"}}, {"CSV": {}})
            bad("select-sse-c-without-key", "accepted")
        except ClientError as e:
            check("select-sse-c-without-key", e.response["ResponseMetadata"]["HTTPStatusCode"] == 400, e)
    try:
        run("sel/data.csv", "SELECT FROM WHERE", {"CSV": {}}, {"CSV": {}})
        bad("select-bad-sql", "accepted")
    except ClientError as e:
        check("select-bad-sql", e.response["ResponseMetadata"]["HTTPStatusCode"] == 400, e)
    try:
        run("sel/missing.csv", "SELECT * FROM S3Object", {"CSV": {}}, {"CSV": {}})
        bad("select-nosuchkey", "accepted")
    except ClientError as e:
        check("select-nosuchkey", e.response["Error"]["Code"] == "NoSuchKey", e)


@case
def multipart_checksum_and_copy_part():
    parts = [os.urandom(5 * 1024 * 1024) for _ in range(3)] + [b"tail"]
    u = s3.create_multipart_upload(Bucket=B, Key="mp/ck", ChecksumAlgorithm="SHA256")["UploadId"]
    done = []
    for i, p in enumerate(parts, 1):
        r = s3.upload_part(Bucket=B, Key="mp/ck", UploadId=u, PartNumber=i, Body=p, ChecksumAlgorithm="SHA256")
        done.append({"PartNumber": i, "ETag": r["ETag"], "ChecksumSHA256": r["ChecksumSHA256"]})
    s3.complete_multipart_upload(Bucket=B, Key="mp/ck", UploadId=u, MultipartUpload={"Parts": done})
    got = s3.get_object(Bucket=B, Key="mp/ck")["Body"].read()
    check("multipart-sha256-roundtrip", got == b"".join(parts))
    u2 = s3.create_multipart_upload(Bucket=B, Key="mp/copy")["UploadId"]
    r = s3.upload_part_copy(Bucket=B, Key="mp/copy", UploadId=u2, PartNumber=1, CopySource={"Bucket": B, "Key": "mp/ck"},
                            CopySourceRange="bytes=0-5242879")
    s3.complete_multipart_upload(Bucket=B, Key="mp/copy", UploadId=u2, MultipartUpload={"Parts": [{"PartNumber": 1, "ETag": r["CopyPartResult"]["ETag"]}]})
    check("upload-part-copy", s3.get_object(Bucket=B, Key="mp/copy")["Body"].read() == parts[0])
    pn = s3.get_object(Bucket=B, Key="mp/ck", PartNumber=2)["Body"].read()
    check("get-by-partnumber", pn == parts[1])


@case
def read_semantics():
    rb = B + "-read"
    s3.create_bucket(Bucket=rb)
    parts = [os.urandom(5 * 1024 * 1024), b"tail"]
    u = s3.create_multipart_upload(Bucket=rb, Key="mp")["UploadId"]
    done = []
    for i, p in enumerate(parts, 1):
        done.append({"PartNumber": i, "ETag": s3.upload_part(Bucket=rb, Key="mp", UploadId=u, PartNumber=i, Body=p)["ETag"]})
    s3.complete_multipart_upload(Bucket=rb, Key="mp", UploadId=u, MultipartUpload={"Parts": done})
    h = s3.head_object(Bucket=rb, Key="mp", PartNumber=2)
    check("head-partnumber-206", h["ResponseMetadata"]["HTTPStatusCode"] == 206 and h["ContentLength"] == 4 and h["PartsCount"] == 2, h)
    g = s3.get_object(Bucket=rb, Key="mp", PartNumber=1)
    check("get-partnumber-range", g["PartsCount"] == 2 and g["ContentRange"].startswith("bytes 0-") and len(g["Body"].read()) == 5 * 1024 * 1024, g["ResponseMetadata"])
    url = s3.generate_presigned_url("get_object", Params={"Bucket": rb, "Key": "mp", "ResponseContentType": "text/x-over",
                                                          "ResponseContentDisposition": "attachment; filename=a.bin"}, ExpiresIn=60)
    r = requests.get(url, headers={"Range": "bytes=0-9"})
    check("response-overrides", r.status_code == 206 and r.headers.get("Content-Type") == "text/x-over"
          and "attachment" in r.headers.get("Content-Disposition", "") and len(r.content) == 10, f"{r.status_code} {r.headers}")
    etag = s3.head_object(Bucket=rb, Key="mp")["ETag"]
    for name, call, code in [("get-if-none-match-304", lambda: s3.get_object(Bucket=rb, Key="mp", IfNoneMatch=etag), 304),
                             ("head-if-match-412", lambda: s3.head_object(Bucket=rb, Key="mp", IfMatch='"nope"'), 412),
                             ("get-range-416", lambda: s3.get_object(Bucket=rb, Key="mp", Range="bytes=999999999-"), 416),
                             ("head-range-partnumber-400", lambda: s3.head_object(Bucket=rb, Key="mp", Range="bytes=0-1", PartNumber=1), 400)]:
        try:
            call()
            bad(name, "no error")
        except ClientError as e:
            check(name, e.response["ResponseMetadata"]["HTTPStatusCode"] == code, e.response["ResponseMetadata"])
    s3.put_object(Bucket=rb, Key="tagged", Body=b"x", Tagging="a=1&b=2")
    check("tag-count-header", s3.get_object(Bucket=rb, Key="tagged").get("TagCount") == 2)
    a = s3.get_object_attributes(Bucket=rb, Key="mp", ObjectAttributes=["ObjectParts", "ObjectSize", "ETag", "StorageClass"], MaxParts=1)
    op = a.get("ObjectParts", {})
    check("attributes-parts", a.get("ObjectSize") == 5 * 1024 * 1024 + 4 and op.get("TotalPartsCount") == 2 and op.get("IsTruncated") is True
          and op["Parts"][0]["Size"] == 5 * 1024 * 1024 and "Checksum" not in a, a)
    s3.put_bucket_versioning(Bucket=rb, VersioningConfiguration={"Status": "Enabled"})
    v1 = s3.put_object(Bucket=rb, Key="v", Body=b"1")["VersionId"]
    dm = s3.delete_object(Bucket=rb, Key="v")
    try:
        s3.get_object(Bucket=rb, Key="v")
        bad("get-delete-marker-404", "found")
    except ClientError as e:
        hh = e.response["ResponseMetadata"]["HTTPHeaders"]
        check("get-delete-marker-404", e.response["ResponseMetadata"]["HTTPStatusCode"] == 404 and hh.get("x-amz-delete-marker") == "true"
              and hh.get("x-amz-version-id") == dm["VersionId"], e.response["ResponseMetadata"])
    check("get-old-version", s3.get_object(Bucket=rb, Key="v", VersionId=v1)["Body"].read() == b"1")
    anon = requests.get(f"{EP}/{rb}/mp")
    check("anonymous-get-403", anon.status_code == 403 and "AccessDenied" in anon.text, anon.text[:200])


@case
def odd_keys_and_metadata():
    for key in ["a b", "ünï/cødé", "a+b", "pct%25", "trail/", "very/" + "deep/" * 20 + "k"]:
        try:
            s3.put_object(Bucket=B, Key=key, Body=b"v", Metadata={"m1": "val", "m2": "u"}, ContentType="text/x-test",
                          CacheControl="max-age=5", ContentDisposition="inline")
            h = s3.head_object(Bucket=B, Key=key)
            check(f"key-{key[:20]!r}", h["Metadata"].get("m1") == "val" and h["ContentType"] == "text/x-test", h)
        except Exception as e:  # noqa: BLE001
            bad(f"key-{key[:20]!r}", e)
    for bad_key in ("x/../y", "dir//dbl"):  # S3 rejects dot segments and empty path segments
        try:
            s3.put_object(Bucket=B, Key=bad_key, Body=b"v")
            bad(f"key-rejected-{bad_key}", "accepted")
        except ClientError as e:
            check(f"key-rejected-{bad_key}", e.response["ResponseMetadata"]["HTTPStatusCode"] == 400, e)
    lst = s3.list_objects_v2(Bucket=B, Prefix="", MaxKeys=1000, EncodingType="url")
    keys = [o["Key"] for o in lst["Contents"]]
    check("list-encoding-url", "a+b" in keys and "a%2Bb" in keys and "pct%2525" in keys, keys[:8])
    r = s3.copy_object(Bucket=B, Key="meta-replaced", CopySource={"Bucket": B, "Key": "a b"}, MetadataDirective="REPLACE", Metadata={"n": "1"})
    check("copy-replace-metadata", s3.head_object(Bucket=B, Key="meta-replaced")["Metadata"] == {"n": "1"}, r)


@case
def time_formats():
    import datetime as dt
    import re
    s3.put_object(Bucket=B, Key="tm/a", Body=b"t")
    r = requests.head(s3.generate_presigned_url("head_object", Params={"Bucket": B, "Key": "tm/a"}, ExpiresIn=60))
    lm = r.headers.get("Last-Modified", "")
    check("last-modified-http-date", re.fullmatch(r"[A-Z][a-z]{2}, \d\d [A-Z][a-z]{2} \d{4} \d\d:\d\d:\d\d GMT", lm) is not None, lm)
    parsed = dt.datetime.strptime(lm, "%a, %d %b %Y %H:%M:%S GMT")
    check("last-modified-is-now", abs((dt.datetime.utcnow() - parsed).total_seconds()) < 120, lm)
    check("date-header-http-date", re.fullmatch(r"[A-Z][a-z]{2}, \d\d [A-Z][a-z]{2} \d{4} \d\d:\d\d:\d\d GMT", r.headers.get("Date", "")) is not None, r.headers.get("Date"))
    xml = requests.get(s3.generate_presigned_url("list_objects_v2", Params={"Bucket": B, "Prefix": "tm/"}, ExpiresIn=60)).text
    m = re.search(r"<LastModified>([^<]+)</LastModified>", xml)
    check("list-lastmodified-iso8601-millis", bool(m) and re.fullmatch(r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z", m.group(1)) is not None, m and m.group(1))
    cutoff = dt.datetime.now(dt.timezone.utc) + dt.timedelta(hours=1)
    try:
        s3.get_object(Bucket=B, Key="tm/a", IfModifiedSince=cutoff)
        bad("if-modified-since-future-304", "no error")
    except ClientError as e:
        check("if-modified-since-future-304", e.response["ResponseMetadata"]["HTTPStatusCode"] == 304, e)
    s3.get_object(Bucket=B, Key="tm/a", IfModifiedSince=dt.datetime.now(dt.timezone.utc) - dt.timedelta(hours=1))
    ok("if-modified-since-past-200")
    try:
        s3.get_object(Bucket=B, Key="tm/a", IfUnmodifiedSince=dt.datetime.now(dt.timezone.utc) - dt.timedelta(hours=1))
        bad("if-unmodified-since-past-412", "no error")
    except ClientError as e:
        check("if-unmodified-since-past-412", e.response["ResponseMetadata"]["HTTPStatusCode"] == 412, e)
    until = dt.datetime.now(dt.timezone.utc) + dt.timedelta(days=2)
    lb = B + "-ret"
    s3.create_bucket(Bucket=lb, ObjectLockEnabledForBucket=True)
    s3.put_object(Bucket=lb, Key="r", Body=b"1", ObjectLockMode="GOVERNANCE", ObjectLockRetainUntilDate=until)
    h = s3.head_object(Bucket=lb, Key="r")
    got = h["ObjectLockRetainUntilDate"]
    check("retain-until-roundtrip", abs((got - until).total_seconds()) < 2, f"{got} vs {until}")
    s3.put_object(Bucket=B, Key="tm/exp", Body=b"1", Expires=dt.datetime(2030, 1, 2, 3, 4, 5, tzinfo=dt.timezone.utc))
    check("expires-roundtrip", s3.head_object(Bucket=B, Key="tm/exp")["ExpiresString"].startswith("Wed, 02 Jan 2030 03:04:05"), s3.head_object(Bucket=B, Key="tm/exp").get("ExpiresString"))


@case
def conditional_and_errors():
    s3.put_object(Bucket=B, Key="cond", Body=b"abc")
    et = s3.head_object(Bucket=B, Key="cond")["ETag"]
    for hdr, val, code in [("IfNoneMatch", et, 304), ("IfMatch", '"zzz"', 412)]:
        try:
            s3.get_object(Bucket=B, Key="cond", **{hdr: val})
            bad(f"cond-{hdr}", "no error")
        except ClientError as e:
            check(f"cond-{hdr}", e.response["ResponseMetadata"]["HTTPStatusCode"] == code, e)
    try:
        s3.put_object(Bucket=B, Key="cond", Body=b"x", IfNoneMatch="*")
        bad("put-if-none-match-star", "overwrote")
    except ClientError as e:
        check("put-if-none-match-star", e.response["ResponseMetadata"]["HTTPStatusCode"] == 412, e)
    try:
        s3.get_object(Bucket=B, Key="nope")
    except ClientError as e:
        check("nosuchkey", e.response["Error"]["Code"] == "NoSuchKey", e)
    try:
        s3.get_object(Bucket="nobucket-xyz", Key="k")
    except ClientError as e:
        check("nosuchbucket", e.response["Error"]["Code"] == "NoSuchBucket", e)
    try:
        s3.get_object(Bucket=B, Key="cond", Range="bytes=100-200")
    except ClientError as e:
        check("invalid-range", e.response["ResponseMetadata"]["HTTPStatusCode"] == 416, e)
    try:
        s3.create_bucket(Bucket=B)
    except ClientError as e:
        check("bucket-exists", e.response["Error"]["Code"] in ("BucketAlreadyOwnedByYou", "BucketAlreadyExists"), e)
    bad_client = boto3.client("s3", endpoint_url=EP, aws_access_key_id=AK, aws_secret_access_key="wrongwrongwrong", region_name="us-east-1")
    try:
        bad_client.list_buckets()
    except ClientError as e:
        check("wrong-secret", e.response["Error"]["Code"] == "SignatureDoesNotMatch", e)


@case
def object_lock_and_acl_surface():
    lb = B + "-lock"
    s3.create_bucket(Bucket=lb, ObjectLockEnabledForBucket=True)
    s3.put_object_lock_configuration(Bucket=lb, ObjectLockConfiguration={"ObjectLockEnabled": "Enabled",
                                     "Rule": {"DefaultRetention": {"Mode": "GOVERNANCE", "Days": 1}}})
    s3.put_object(Bucket=lb, Key="locked", Body=b"1")
    v = s3.list_object_versions(Bucket=lb)["Versions"][0]["VersionId"]
    try:
        s3.delete_object(Bucket=lb, Key="locked", VersionId=v)
        bad("object-lock-blocks-delete", "deleted")
    except ClientError as e:
        check("object-lock-blocks-delete", e.response["ResponseMetadata"]["HTTPStatusCode"] in (400, 403), e)
    s3.delete_object(Bucket=lb, Key="locked", VersionId=v, BypassGovernanceRetention=True)
    ok("object-lock-bypass")
    acl = s3.get_bucket_acl(Bucket=B)
    check("get-bucket-acl", "Owner" in acl, acl)
    s3.put_bucket_cors(Bucket=B, CORSConfiguration={"CORSRules": [{"AllowedMethods": ["GET"], "AllowedOrigins": ["*"]}]})
    check("cors-roundtrip", s3.get_bucket_cors(Bucket=B)["CORSRules"][0]["AllowedMethods"] == ["GET"])
    s3.put_bucket_notification_configuration(Bucket=B, NotificationConfiguration={})
    ok("notification-empty")


def write_ssec(sse_c):
    data = os.urandom(300_000)
    s3.put_object(Bucket=B, Key="wp/ssec", Body=data, **sse_c)
    h = s3.head_object(Bucket=B, Key="wp/ssec", **sse_c)
    check("put-sse-c-head", h.get("SSECustomerAlgorithm") == "AES256", h)
    check("put-sse-c-roundtrip", s3.get_object(Bucket=B, Key="wp/ssec", **sse_c)["Body"].read() == data)
    try:
        s3.get_object(Bucket=B, Key="wp/ssec")
        bad("sse-c-needs-key", "read without key")
    except ClientError as e:
        check("sse-c-needs-key", e.response["ResponseMetadata"]["HTTPStatusCode"] == 400, e)
    u = s3.create_multipart_upload(Bucket=B, Key="wp/ssec-mp", **sse_c)["UploadId"]
    chunks = [os.urandom(5 * 1024 * 1024), os.urandom(1000)]
    done = []
    for i, c in enumerate(chunks, 1):
        r = s3.upload_part(Bucket=B, Key="wp/ssec-mp", UploadId=u, PartNumber=i, Body=c, **sse_c)
        done.append({"PartNumber": i, "ETag": r["ETag"]})
    s3.complete_multipart_upload(Bucket=B, Key="wp/ssec-mp", UploadId=u, MultipartUpload={"Parts": done})
    check("sse-c-multipart-roundtrip", s3.get_object(Bucket=B, Key="wp/ssec-mp", **sse_c)["Body"].read() == b"".join(chunks))


def anonymous_tagged_put():
    """The request tags of a PUT are part of its authorization: a bucket policy that allows anonymous writes only for
    objects tagged k=v lets exactly those through."""
    import json
    pol = {"Version": "2012-10-17", "Statement": [{"Effect": "Allow", "Principal": {"AWS": ["*"]}, "Action": ["s3:PutObject"],
           "Resource": [f"arn:aws:s3:::{B}/anon/*"], "Condition": {"StringEquals": {"s3:RequestObjectTag/k": "v"}}}]}
    s3.put_bucket_policy(Bucket=B, Policy=json.dumps(pol))
    url = f"{EP}/{B}/anon/x"
    check("anonymous-put-with-matching-tag", requests.put(url, data=b"1", headers={"x-amz-tagging": "k=v"}).status_code == 200)
    check("anonymous-put-without-tag-denied", requests.put(url, data=b"1").status_code == 403)
    check("anonymous-put-other-tag-denied", requests.put(url, data=b"1", headers={"x-amz-tagging": "k=other"}).status_code == 403)
    s3.delete_bucket_policy(Bucket=B)


@case
def write_pipeline():
    """PutObject / multipart through the full write pipeline: SSE-C, tagging header, storage class, preconditions,
    object lock headers, ListParts and ListMultipartUploads paging, idempotent abort."""
    import datetime
    sse_c = dict(SSECustomerAlgorithm="AES256", SSECustomerKey="k" * 32)
    if EP.startswith("https"):
        write_ssec(sse_c)
    else:
        try:  # the key would travel in the clear
            s3.put_object(Bucket=B, Key="wp/ssec", Body=b"x", **sse_c)
            bad("sse-c-needs-tls", "accepted over plain http")
        except ClientError as e:
            check("sse-c-needs-tls", e.response["ResponseMetadata"]["HTTPStatusCode"] == 400, e)
    s3.put_object(Bucket=B, Key="wp/tag", Body=b"t", Tagging="a=1&b=2")
    check("put-tagging-header", len(s3.get_object_tagging(Bucket=B, Key="wp/tag")["TagSet"]) == 2)
    try:
        s3.put_object(Bucket=B, Key="wp/class", Body=b"t", StorageClass="NOPE")
        bad("invalid-storage-class", "accepted")
    except ClientError as e:
        check("invalid-storage-class", e.response["Error"]["Code"] == "InvalidStorageClass", e)
    et = s3.put_object(Bucket=B, Key="wp/cond", Body=b"1")["ETag"]
    s3.put_object(Bucket=B, Key="wp/cond", Body=b"2", IfMatch=et)
    ok("put-if-match")
    try:
        s3.put_object(Bucket=B, Key="wp/cond", Body=b"3", IfMatch='"zzz"')
        bad("put-if-match-mismatch", "overwrote")
    except ClientError as e:
        check("put-if-match-mismatch", e.response["ResponseMetadata"]["HTTPStatusCode"] == 412, e)
    check("put-md5", s3.put_object(Bucket=B, Key="wp/md5", Body=b"abc", ContentMD5=base64.b64encode(hashlib.md5(b"abc").digest()).decode())["ETag"] == '"' + hashlib.md5(b"abc").hexdigest() + '"')
    anonymous_tagged_put()
    lb = B + "-wl"
    s3.create_bucket(Bucket=lb, ObjectLockEnabledForBucket=True)
    until = datetime.datetime.now(datetime.timezone.utc) + datetime.timedelta(days=1)
    s3.put_object(Bucket=lb, Key="held", Body=b"1", ObjectLockMode="GOVERNANCE", ObjectLockRetainUntilDate=until, ObjectLockLegalHoldStatus="ON")
    ret = s3.get_object_retention(Bucket=lb, Key="held")["Retention"]
    hold = s3.get_object_legal_hold(Bucket=lb, Key="held")["LegalHold"]
    check("put-object-lock-headers", ret["Mode"] == "GOVERNANCE" and abs((ret["RetainUntilDate"] - until).total_seconds()) < 2 and hold["Status"] == "ON", (ret, hold))
    try:
        s3.put_object(Bucket=B, Key="wp/nolock", Body=b"1", ObjectLockMode="GOVERNANCE", ObjectLockRetainUntilDate=until)
        bad("object-lock-on-plain-bucket", "accepted")
    except ClientError as e:
        check("object-lock-on-plain-bucket", e.response["ResponseMetadata"]["HTTPStatusCode"] == 400, e)
    u = s3.create_multipart_upload(Bucket=B, Key="wp/lp")["UploadId"]
    for i in (1, 2, 3):
        s3.upload_part(Bucket=B, Key="wp/lp", UploadId=u, PartNumber=i, Body=b"x" * 1000)
    p1 = s3.list_parts(Bucket=B, Key="wp/lp", UploadId=u, MaxParts=2)
    check("list-parts-page1", [p["PartNumber"] for p in p1["Parts"]] == [1, 2] and p1["IsTruncated"] and p1["NextPartNumberMarker"] == 2, p1)
    p2 = s3.list_parts(Bucket=B, Key="wp/lp", UploadId=u, PartNumberMarker=2)
    check("list-parts-page2", [p["PartNumber"] for p in p2["Parts"]] == [3] and not p2["IsTruncated"] and p2["Parts"][0]["Size"] == 1000, p2)
    u2 = s3.create_multipart_upload(Bucket=B, Key="wp/lp2")["UploadId"]
    lu = s3.list_multipart_uploads(Bucket=B, Prefix="wp/lp", MaxUploads=1)
    check("list-uploads-truncated", len(lu["Uploads"]) == 1 and lu["IsTruncated"] and lu.get("NextKeyMarker"), lu)
    lu2 = s3.list_multipart_uploads(Bucket=B, Prefix="wp/", Delimiter="/")
    check("list-uploads-prefix-delimiter", {x["Key"] for x in lu2.get("Uploads", [])} >= {"wp/lp", "wp/lp2"}, lu2)
    lu3 = s3.list_multipart_uploads(Bucket=B, Prefix="wp/", Delimiter="p")
    check("list-uploads-common-prefix", [c["Prefix"] for c in lu3.get("CommonPrefixes", [])] == ["wp/lp"], lu3)
    s3.abort_multipart_upload(Bucket=B, Key="wp/lp", UploadId=u)
    s3.abort_multipart_upload(Bucket=B, Key="wp/lp2", UploadId=u2)
    try:
        s3.abort_multipart_upload(Bucket=B, Key="wp/lp", UploadId=u)
        ok("abort-twice")
    except ClientError as e:
        check("abort-twice", e.response["Error"]["Code"] == "NoSuchUpload", e)


def one_cycle(i, size):
    c = client()
    key = f"stress/o{i}"
    body = os.urandom(size)
    c.put_object(Bucket=B, Key=key, Body=body)
    got = c.get_object(Bucket=B, Key=key)["Body"].read()
    if got != body:
        raise RuntimeError(f"body mismatch {key}")
    lo = i * 1000
    rng = c.get_object(Bucket=B, Key=key, Range=f"bytes={lo}-{lo + 4095}")["Body"].read()
    if rng != body[lo:lo + 4096]:
        raise RuntimeError(f"range mismatch {key}")
    return key


@case
def stress_parallel_put_get():
    rounds, workers, size = int(os.environ.get("ROUNDS", "3")), 8, 10 * 1024 * 1024
    t0 = time.time()
    for r in range(rounds):
        with ThreadPoolExecutor(workers) as ex:
            futs = [ex.submit(one_cycle, r * 100 + i, size) for i in range(workers)]
            errs = [f.exception() for f in futs if f.exception()]
        check(f"stress-round-{r}", not errs, errs[:2])
    print(f"stress took {time.time() - t0:.1f}s", flush=True)


@case
def stress_same_key_and_mixed():
    c = client()
    errs = []

    def overwrite(i):
        try:
            client().put_object(Bucket=B, Key="stress/same", Body=bytes([i]) * 2_000_000)
        except Exception as e:  # noqa: BLE001
            errs.append(e)

    def reader():
        try:
            for _ in range(10):
                try:
                    b = client().get_object(Bucket=B, Key="stress/same")["Body"].read()
                except ClientError as e:
                    if e.response["Error"]["Code"] != "NoSuchKey":
                        raise
                    continue
                if len(set(b)) != 1:
                    raise RuntimeError("torn read of same-key overwrite")
        except Exception as e:  # noqa: BLE001
            errs.append(e)

    def lister():
        try:
            for _ in range(10):
                client().list_objects_v2(Bucket=B, Prefix="stress/")
        except Exception as e:  # noqa: BLE001
            errs.append(e)

    ths = [threading.Thread(target=overwrite, args=(i,)) for i in range(8)] + [threading.Thread(target=reader) for _ in range(4)] \
        + [threading.Thread(target=lister) for _ in range(2)]
    [t.start() for t in ths]
    [t.join() for t in ths]
    check("stress-same-key-mixed", not errs, errs[:2])
    c.delete_objects(Bucket=B, Delete={"Objects": [{"Key": "stress/same"}]})


@case
def stress_parallel_multipart():
    def mp(i):
        c = client()
        parts = [os.urandom(5 * 1024 * 1024) for _ in range(3)]
        u = c.create_multipart_upload(Bucket=B, Key=f"stress/mp{i}")["UploadId"]
        with ThreadPoolExecutor(3) as ex:
            res = list(ex.map(lambda ip: c.upload_part(Bucket=B, Key=f"stress/mp{i}", UploadId=u, PartNumber=ip[0], Body=ip[1]), enumerate(parts, 1)))
        c.complete_multipart_upload(Bucket=B, Key=f"stress/mp{i}", UploadId=u,
                                    MultipartUpload={"Parts": [{"PartNumber": n, "ETag": r["ETag"]} for n, r in enumerate(res, 1)]})
        return c.get_object(Bucket=B, Key=f"stress/mp{i}")["Body"].read() == b"".join(parts)
    with ThreadPoolExecutor(4) as ex:
        res = list(ex.map(mp, range(4)))
    check("stress-parallel-multipart", all(res), res)


def refused(fn, status, name):
    """The call must fail with the HTTP status (and the answer must not be a success)."""
    try:
        fn()
        bad(name, "accepted")
    except ClientError as e:
        check(name, e.response["ResponseMetadata"]["HTTPStatusCode"] == status, e)


@case
def copy_object_directives_and_preconditions():
    """CopyObject: metadata and tagging directives, self-copy rules, copy-source preconditions, invalid sources, the
    result document and the checksum the client asks for."""
    import datetime
    data = os.urandom(70_000)
    s3.put_object(Bucket=B, Key="cp/src", Body=data, Metadata={"m1": "v1"}, ContentType="text/x-src", Tagging="t1=a")
    et = s3.head_object(Bucket=B, Key="cp/src")["ETag"]
    r = s3.copy_object(Bucket=B, Key="cp/plain", CopySource={"Bucket": B, "Key": "cp/src"})
    check("copy-result-etag", r["CopyObjectResult"]["ETag"] == et and "LastModified" in r["CopyObjectResult"], r)
    h = s3.head_object(Bucket=B, Key="cp/plain")
    check("copy-keeps-metadata", h["Metadata"] == {"m1": "v1"} and h["ContentType"] == "text/x-src", h)
    check("copy-keeps-tags", s3.get_object_tagging(Bucket=B, Key="cp/plain")["TagSet"] == [{"Key": "t1", "Value": "a"}])
    check("copy-body", s3.get_object(Bucket=B, Key="cp/plain")["Body"].read() == data)
    s3.copy_object(Bucket=B, Key="cp/replaced", CopySource={"Bucket": B, "Key": "cp/src"}, MetadataDirective="REPLACE",
                   Metadata={"m2": "v2"}, ContentType="text/x-new", TaggingDirective="REPLACE", Tagging="t2=b")
    h = s3.head_object(Bucket=B, Key="cp/replaced")
    check("copy-replace-metadata-and-type", h["Metadata"] == {"m2": "v2"} and h["ContentType"] == "text/x-new", h)
    check("copy-replace-tags", s3.get_object_tagging(Bucket=B, Key="cp/replaced")["TagSet"] == [{"Key": "t2", "Value": "b"}])
    src = {"Bucket": B, "Key": "cp/src"}
    refused(lambda: s3.copy_object(Bucket=B, Key="cp/bad", CopySource=src, MetadataDirective="NOPE"), 400, "copy-invalid-metadata-directive")
    refused(lambda: s3.copy_object(Bucket=B, Key="cp/bad", CopySource=src, TaggingDirective="NOPE"), 400, "copy-invalid-tagging-directive")
    refused(lambda: s3.copy_object(Bucket=B, Key="cp/src", CopySource=src), 400, "copy-onto-itself-refused")
    r = s3.copy_object(Bucket=B, Key="cp/src", CopySource=src, MetadataDirective="REPLACE", Metadata={"m1": "v3"})
    check("copy-onto-itself-replace", s3.head_object(Bucket=B, Key="cp/src")["Metadata"] == {"m1": "v3"})
    check("copy-onto-itself-result-etag", r["CopyObjectResult"].get("ETag") == et, r)
    et = s3.head_object(Bucket=B, Key="cp/src")["ETag"]
    refused(lambda: s3.copy_object(Bucket=B, Key="cp/pre", CopySource=src, CopySourceIfMatch='"zzz"'), 412, "copy-if-match-mismatch")
    refused(lambda: s3.copy_object(Bucket=B, Key="cp/pre", CopySource=src, CopySourceIfNoneMatch=et), 412, "copy-if-none-match-equal")
    future = datetime.datetime.now(datetime.timezone.utc) + datetime.timedelta(hours=1)
    past = datetime.datetime.now(datetime.timezone.utc) - datetime.timedelta(hours=1)
    refused(lambda: s3.copy_object(Bucket=B, Key="cp/pre", CopySource=src, CopySourceIfModifiedSince=future), 412, "copy-if-modified-since-future")
    refused(lambda: s3.copy_object(Bucket=B, Key="cp/pre", CopySource=src, CopySourceIfUnmodifiedSince=past), 412, "copy-if-unmodified-since-past")
    s3.copy_object(Bucket=B, Key="cp/pre", CopySource=src, CopySourceIfMatch=et, CopySourceIfUnmodifiedSince=future, CopySourceIfModifiedSince=past)
    ok("copy-preconditions-hold")
    refused(lambda: s3.copy_object(Bucket=B, Key="cp/x", CopySource={"Bucket": B, "Key": "cp/missing"}), 404, "copy-missing-source")
    refused(lambda: s3.copy_object(Bucket=B, Key="cp/x", CopySource={"Bucket": B + "-nobucket", "Key": "k"}), 404, "copy-missing-source-bucket")
    refused(lambda: s3.copy_object(Bucket=B, Key="cp/x", CopySource=src, StorageClass="NOPE"), 400, "copy-invalid-storage-class")
    r = s3.copy_object(Bucket=B, Key="cp/sha", CopySource=src, ChecksumAlgorithm="SHA256")
    want = base64.b64encode(hashlib.sha256(data).digest()).decode()
    check("copy-checksum-algorithm", r["CopyObjectResult"].get("ChecksumSHA256") == want, r)
    check("copy-checksum-stored", s3.head_object(Bucket=B, Key="cp/sha", ChecksumMode="ENABLED").get("ChecksumSHA256") == want)
    s3.copy_object(Bucket=B, Key="cp/odd key+%", CopySource=src)
    check("copy-odd-destination-key", s3.get_object(Bucket=B, Key="cp/odd key+%")["Body"].read() == data)


@case
def copy_object_sse_and_versions():
    """CopyObject with SSE-S3 on either side (re-encryption, decryption), SSE-C over TLS and version ids."""
    data = os.urandom(200_000)
    s3.put_object(Bucket=B, Key="cs/plain", Body=data)
    r = s3.copy_object(Bucket=B, Key="cs/enc", CopySource={"Bucket": B, "Key": "cs/plain"}, ServerSideEncryption="AES256")
    check("copy-to-sse-s3-header", r.get("ServerSideEncryption") == "AES256", r)
    check("copy-to-sse-s3-head", s3.head_object(Bucket=B, Key="cs/enc").get("ServerSideEncryption") == "AES256")
    check("copy-to-sse-s3-body", s3.get_object(Bucket=B, Key="cs/enc")["Body"].read() == data)
    s3.copy_object(Bucket=B, Key="cs/dec", CopySource={"Bucket": B, "Key": "cs/enc"})
    check("copy-from-sse-s3-plain", "ServerSideEncryption" not in s3.head_object(Bucket=B, Key="cs/dec"))
    check("copy-from-sse-s3-body", s3.get_object(Bucket=B, Key="cs/dec")["Body"].read() == data)
    s3.copy_object(Bucket=B, Key="cs/enc2", CopySource={"Bucket": B, "Key": "cs/enc"}, ServerSideEncryption="AES256")
    check("copy-sse-s3-to-sse-s3", s3.get_object(Bucket=B, Key="cs/enc2")["Body"].read() == data)
    s3.copy_object(Bucket=B, Key="cs/enc", CopySource={"Bucket": B, "Key": "cs/enc"}, ServerSideEncryption="AES256")
    check("copy-sse-s3-onto-itself", s3.get_object(Bucket=B, Key="cs/enc")["Body"].read() == data)
    if EP.startswith("https"):
        copy_sse_c(data)
    vb = B + "-cv"
    s3.create_bucket(Bucket=vb)
    s3.put_bucket_versioning(Bucket=vb, VersioningConfiguration={"Status": "Enabled"})
    v1 = s3.put_object(Bucket=vb, Key="k", Body=b"one")["VersionId"]
    v2 = s3.put_object(Bucket=vb, Key="k", Body=b"two")["VersionId"]
    r = s3.copy_object(Bucket=vb, Key="k-copy", CopySource={"Bucket": vb, "Key": "k", "VersionId": v1})
    check("copy-source-version-id", r.get("CopySourceVersionId") == v1 and r.get("VersionId"), r)
    check("copy-source-version-body", s3.get_object(Bucket=vb, Key="k-copy")["Body"].read() == b"one")
    r = s3.copy_object(Bucket=vb, Key="k", CopySource={"Bucket": vb, "Key": "k", "VersionId": v1}, MetadataDirective="REPLACE", Metadata={"a": "b"})
    check("copy-version-onto-itself-new-version", r["VersionId"] not in (v1, v2), r)
    refused(lambda: s3.copy_object(Bucket=vb, Key="x", CopySource={"Bucket": vb, "Key": "k", "VersionId": "not-a-version"}), 404, "copy-bad-version-id")
    s3.copy_object(Bucket=B, Key="cs/from-versioned", CopySource={"Bucket": vb, "Key": "k", "VersionId": v2})
    check("copy-across-buckets-from-version", s3.get_object(Bucket=B, Key="cs/from-versioned")["Body"].read() == b"two")
    for v in s3.list_object_versions(Bucket=vb).get("Versions", []):
        s3.delete_object(Bucket=vb, Key=v["Key"], VersionId=v["VersionId"])
    s3.delete_bucket(Bucket=vb)


def part_copy_upload(key, source, ranges, **upload):
    """Copies `ranges` of `source` as the parts of a new upload `key` and completes it; returns the CopyPartResults."""
    u = s3.create_multipart_upload(Bucket=B, Key=key, **upload)["UploadId"]
    results, done = [], []
    for i, rng in enumerate(ranges, 1):
        r = s3.upload_part_copy(Bucket=B, Key=key, UploadId=u, PartNumber=i, CopySource=source, CopySourceRange=rng,
                                **{k: v for k, v in upload.items() if k.startswith("SSECustomer")})
        results.append(r)
        done.append({"PartNumber": i, "ETag": r["CopyPartResult"]["ETag"]})
    s3.complete_multipart_upload(Bucket=B, Key=key, UploadId=u, MultipartUpload={"Parts": done})
    return results


def part_copy_errors(src_key):
    """The refusals of UploadPartCopy: a range outside the source, a failed precondition, a missing source, SSE-KMS."""
    u = s3.create_multipart_upload(Bucket=B, Key="pc/err")["UploadId"]
    base = dict(Bucket=B, Key="pc/err", UploadId=u, PartNumber=1)

    def refused(name, status, via=s3, **kw):
        try:
            via.upload_part_copy(**base, **kw)
            bad(name, "accepted")
        except ClientError as e:
            check(name, e.response["ResponseMetadata"]["HTTPStatusCode"] == status, e.response["Error"])

    src = {"Bucket": B, "Key": src_key}
    refused("part-copy-range-outside", 400, CopySource=src, CopySourceRange="bytes=0-999999999")
    refused("part-copy-precondition-412", 412, CopySource=src, CopySourceIfMatch='"nope"')
    refused("part-copy-missing-source", 404, CopySource={"Bucket": B, "Key": "pc/none"})
    kms = client()  # the SDK has no SSE-KMS parameter on a part copy: the header is added by hand
    kms.meta.events.register("before-sign.s3.UploadPartCopy", lambda request, **kw: request.headers.add_header("x-amz-server-side-encryption", "aws:kms"))
    refused("part-copy-kms-not-implemented", 501, via=kms, CopySource=src)
    s3.abort_multipart_upload(Bucket=B, Key="pc/err", UploadId=u)


def part_copy_versioned():
    vb = B + "-pcv"
    s3.create_bucket(Bucket=vb)
    s3.put_bucket_versioning(Bucket=vb, VersioningConfiguration={"Status": "Enabled"})
    v1 = s3.put_object(Bucket=vb, Key="v", Body=b"first version")["VersionId"]
    s3.put_object(Bucket=vb, Key="v", Body=b"second version, longer")
    u = s3.create_multipart_upload(Bucket=vb, Key="dst")["UploadId"]
    r = s3.upload_part_copy(Bucket=vb, Key="dst", UploadId=u, PartNumber=1, CopySource={"Bucket": vb, "Key": "v", "VersionId": v1})
    check("part-copy-source-version-id", r.get("CopySourceVersionId") == v1, r)
    s3.complete_multipart_upload(Bucket=vb, Key="dst", UploadId=u, MultipartUpload={"Parts": [{"PartNumber": 1, "ETag": r["CopyPartResult"]["ETag"]}]})
    check("part-copy-versioned-content", s3.get_object(Bucket=vb, Key="dst")["Body"].read() == b"first version")
    for v in s3.list_object_versions(Bucket=vb).get("Versions", []):
        s3.delete_object(Bucket=vb, Key=v["Key"], VersionId=v["VersionId"])
    s3.delete_bucket(Bucket=vb)


def copy_sse_c(data):
    sse_c = dict(SSECustomerAlgorithm="AES256", SSECustomerKey="k" * 32)
    src_c = dict(CopySourceSSECustomerAlgorithm="AES256", CopySourceSSECustomerKey="k" * 32)
    s3.copy_object(Bucket=B, Key="cs/c1", CopySource={"Bucket": B, "Key": "cs/plain"}, **sse_c)
    check("copy-to-sse-c", s3.get_object(Bucket=B, Key="cs/c1", **sse_c)["Body"].read() == data)
    s3.copy_object(Bucket=B, Key="cs/c2", CopySource={"Bucket": B, "Key": "cs/c1"}, **src_c)
    check("copy-from-sse-c", s3.get_object(Bucket=B, Key="cs/c2")["Body"].read() == data)
    new = dict(SSECustomerAlgorithm="AES256", SSECustomerKey="n" * 32)
    s3.copy_object(Bucket=B, Key="cs/c1", CopySource={"Bucket": B, "Key": "cs/c1"}, **src_c, **new)
    check("copy-sse-c-key-rotation", s3.get_object(Bucket=B, Key="cs/c1", **new)["Body"].read() == data)
    refused(lambda: s3.copy_object(Bucket=B, Key="cs/c3", CopySource={"Bucket": B, "Key": "cs/c2"}, **src_c), 400, "copy-sse-c-wrong-source-headers")


@case
def restore_object_answers():
    """RestoreObject without a tier backend: the error answers of the handler (a plain object cannot be restored)."""
    s3.put_object(Bucket=B, Key="restore/plain", Body=b"x")

    def answer(key, **kw):
        try:
            s3.restore_object(Bucket=B, Key=key, **kw)
            return "accepted", 200
        except ClientError as e:
            return e.response["Error"]["Code"], e.response["ResponseMetadata"]["HTTPStatusCode"]
    check("restore-not-tiered", answer("restore/plain", RestoreRequest={"Days": 1}) == ("InvalidObjectState", 403))
    check("restore-missing-key", answer("restore/missing", RestoreRequest={"Days": 1}) == ("NoSuchKey", 404))
    check("restore-empty-body", answer("restore/plain")[1] == 400, answer("restore/plain"))


@case
def upload_part_copy_pipeline():
    """UploadPartCopy: ranges of a plain source into a plain, an SSE-S3 and (over TLS) an SSE-C upload, the refusals, a version."""
    data = os.urandom(6 * 1024 * 1024)
    s3.put_object(Bucket=B, Key="pc/src", Body=data)
    src, five = {"Bucket": B, "Key": "pc/src"}, 5 * 1024 * 1024
    ranges = [f"bytes=0-{five - 1}", f"bytes={five}-{len(data) - 1}"]
    res = part_copy_upload("pc/plain", src, ranges)
    check("part-copy-plain-roundtrip", s3.get_object(Bucket=B, Key="pc/plain")["Body"].read() == data)
    check("part-copy-result-etag-last-modified", all(r["CopyPartResult"].get("ETag") and r["CopyPartResult"].get("LastModified") for r in res), res)
    part_copy_errors("pc/src")
    part_copy_versioned()
    part_copy_upload("pc/sse-s3", src, ranges, ServerSideEncryption="AES256")
    h = s3.head_object(Bucket=B, Key="pc/sse-s3")
    check("part-copy-sse-s3-stored-encrypted", h.get("ServerSideEncryption") == "AES256", h)
    check("part-copy-sse-s3-roundtrip", s3.get_object(Bucket=B, Key="pc/sse-s3")["Body"].read() == data)
    if EP.startswith("https"):
        sse_c = dict(SSECustomerAlgorithm="AES256", SSECustomerKey="c" * 32)
        part_copy_upload("pc/sse-c", src, ranges, **sse_c)
        check("part-copy-sse-c-roundtrip", s3.get_object(Bucket=B, Key="pc/sse-c", **sse_c)["Body"].read() == data)


def code_of(fn, **kw):
    """The S3 error code of a call that is expected to fail ("OK" when it does not)."""
    try:
        fn(**kw)
        return "OK"
    except ClientError as e:
        return e.response["Error"]["Code"]


def public_policy(bucket):
    """Anonymous list and put. The policy status asks both without an object name, so the bucket itself must be a resource."""
    arn = f"arn:aws:s3:::{bucket}"
    return {"Version": "2012-10-17", "Statement": [{"Effect": "Allow", "Principal": "*", "Resource": [arn, arn + "/*"],
                                                    "Action": ["s3:ListBucket", "s3:PutObject"]}]}


def policy_cases(cb):
    check("policy-none", code_of(s3.get_bucket_policy, Bucket=cb) == "NoSuchBucketPolicy")
    check("policy-status-private", s3.get_bucket_policy_status(Bucket=cb)["PolicyStatus"]["IsPublic"] is False)
    s3.put_bucket_policy(Bucket=cb, Policy=json.dumps(public_policy(cb)))
    got = json.loads(s3.get_bucket_policy(Bucket=cb)["Policy"])
    check("policy-roundtrip", len(got["Statement"]) == 1, got)
    check("policy-status-public", s3.get_bucket_policy_status(Bucket=cb)["PolicyStatus"]["IsPublic"] is True)
    check("policy-malformed", code_of(s3.put_bucket_policy, Bucket=cb, Policy="not json") == "MalformedPolicy")
    big = json.dumps({"Version": "2012-10-17", "Statement": [], "Id": "x" * 25000})
    check("policy-too-large", code_of(s3.put_bucket_policy, Bucket=cb, Policy=big) == "PolicyTooLarge")
    foreign = public_policy(cb + "-other")
    check("policy-other-bucket", code_of(s3.put_bucket_policy, Bucket=cb, Policy=json.dumps(foreign)) == "MalformedPolicy")
    s3.delete_bucket_policy(Bucket=cb)
    check("policy-deleted", code_of(s3.get_bucket_policy, Bucket=cb) == "NoSuchBucketPolicy")


def with_bad_md5(operation, fn, **kw):
    """The call with a Content-MD5 that does not match its body."""
    def flip(request, **_):
        for name in [h for h in request.headers.keys() if h.lower().startswith("x-amz-checksum-") or h.lower() == "content-md5"]:
            del request.headers[name]
        request.headers.add_header("Content-MD5", "AAAAAAAAAAAAAAAAAAAAAA==")
    event = f"before-sign.s3.{operation}"
    s3.meta.events.register(event, flip)
    try:
        return code_of(fn, **kw)
    finally:
        s3.meta.events.unregister(event, flip)


def cors_cases(cb):
    check("cors-none", code_of(s3.get_bucket_cors, Bucket=cb) == "NoSuchCORSConfiguration")
    rule = {"ID": "r1", "AllowedOrigins": ["https://a.example"], "AllowedMethods": ["GET", "PUT"], "AllowedHeaders": ["*"],
            "ExposeHeaders": ["etag"], "MaxAgeSeconds": 3000}
    s3.put_bucket_cors(Bucket=cb, CORSConfiguration={"CORSRules": [rule]})
    got = s3.get_bucket_cors(Bucket=cb)["CORSRules"][0]
    check("cors-roundtrip", got == rule, got)
    check("cors-invalid-method", code_of(s3.put_bucket_cors, Bucket=cb, CORSConfiguration={
        "CORSRules": [{"AllowedOrigins": ["*"], "AllowedMethods": ["FETCH"]}]}) == "MalformedXML")
    check("cors-bad-digest", with_bad_md5("PutBucketCors", s3.put_bucket_cors, Bucket=cb,
                                          CORSConfiguration={"CORSRules": [rule]}) == "BadDigest")
    s3.delete_bucket_cors(Bucket=cb)
    check("cors-deleted", code_of(s3.get_bucket_cors, Bucket=cb) == "NoSuchCORSConfiguration")


def lifecycle_cases(cb):
    check("lifecycle-none", code_of(s3.get_bucket_lifecycle_configuration, Bucket=cb) == "NoSuchLifecycleConfiguration")
    rules = [{"ID": "a", "Status": "Enabled", "Filter": {"Prefix": "tmp/"}, "Expiration": {"Days": 7}},
             {"ID": "b", "Status": "Enabled", "Filter": {"And": {"Prefix": "p/", "Tags": [{"Key": "k", "Value": "v"}]}},
              "Expiration": {"Days": 30}}]
    s3.put_bucket_lifecycle_configuration(Bucket=cb, LifecycleConfiguration={"Rules": rules})
    got = s3.get_bucket_lifecycle_configuration(Bucket=cb)["Rules"]
    check("lifecycle-roundtrip", [r["ID"] for r in got] == ["a", "b"] and got[0]["Expiration"]["Days"] == 7, got)
    dup = [rules[0], dict(rules[0])]
    check("lifecycle-duplicate-id", code_of(s3.put_bucket_lifecycle_configuration, Bucket=cb,
                                            LifecycleConfiguration={"Rules": dup}) == "InvalidArgument")
    check("lifecycle-bad-digest", with_bad_md5("PutBucketLifecycleConfiguration", s3.put_bucket_lifecycle_configuration,
                                               Bucket=cb, LifecycleConfiguration={"Rules": rules}) == "BadDigest")
    s3.delete_bucket_lifecycle(Bucket=cb)
    check("lifecycle-deleted", code_of(s3.get_bucket_lifecycle_configuration, Bucket=cb) == "NoSuchLifecycleConfiguration")


def lock_and_encryption_cases(cb):
    check("lock-config-none", code_of(s3.get_object_lock_configuration, Bucket=cb) == "ObjectLockConfigurationNotFoundError")
    lock = {"ObjectLockEnabled": "Enabled", "Rule": {"DefaultRetention": {"Mode": "GOVERNANCE", "Days": 1}}}
    check("lock-config-not-allowed", code_of(s3.put_object_lock_configuration, Bucket=cb, ObjectLockConfiguration=lock)
          == "InvalidBucketState")
    lb = cb + "-lock"
    s3.create_bucket(Bucket=lb, ObjectLockEnabledForBucket=True)
    s3.put_object_lock_configuration(Bucket=lb, ObjectLockConfiguration=lock)
    got = s3.get_object_lock_configuration(Bucket=lb)["ObjectLockConfiguration"]
    check("lock-config-roundtrip", got == lock, got)
    both = {"ObjectLockEnabled": "Enabled", "Rule": {"DefaultRetention": {"Mode": "GOVERNANCE", "Days": 1, "Years": 1}}}
    check("lock-config-days-and-years", code_of(s3.put_object_lock_configuration, Bucket=lb, ObjectLockConfiguration=both)
          == "InvalidArgument")
    check("encryption-none", code_of(s3.get_bucket_encryption, Bucket=cb) == "ServerSideEncryptionConfigurationNotFoundError")
    two = {"Rules": [{"ApplyServerSideEncryptionByDefault": {"SSEAlgorithm": "AES256"}}] * 2}
    check("encryption-two-rules", code_of(s3.put_bucket_encryption, Bucket=cb, ServerSideEncryptionConfiguration=two) == "MalformedXML")
    one = {"Rules": [{"ApplyServerSideEncryptionByDefault": {"SSEAlgorithm": "AES256"}}]}
    s3.put_bucket_encryption(Bucket=cb, ServerSideEncryptionConfiguration=one)
    got = s3.get_bucket_encryption(Bucket=cb)["ServerSideEncryptionConfiguration"]
    check("encryption-roundtrip", got == one, got)
    s3.delete_bucket_encryption(Bucket=cb)
    check("encryption-deleted", code_of(s3.get_bucket_encryption, Bucket=cb) == "ServerSideEncryptionConfigurationNotFoundError")


def notification_and_replication_cases(cb):
    got = s3.get_bucket_notification_configuration(Bucket=cb)
    check("notification-empty-get", not any(k in got for k in ("QueueConfigurations", "TopicConfigurations")), got)
    queue = {"QueueConfigurations": [{"QueueArn": "arn:s3lite:sqs::1:webhook", "Events": ["s3:ObjectCreated:*"]}]}
    check("notification-unknown-target", code_of(s3.put_bucket_notification_configuration, Bucket=cb,
                                                 NotificationConfiguration=queue) == "InvalidArgument")
    repl = {"Role": "arn:s3lite:replication::none:dest", "Rules": [{"Status": "Enabled", "Priority": 1, "Filter": {"Prefix": ""},
            "DeleteMarkerReplication": {"Status": "Disabled"}, "Destination": {"Bucket": "arn:aws:s3:::dest"}}]}
    check("replication-none", code_of(s3.get_bucket_replication, Bucket=cb) == "ReplicationConfigurationNotFoundError")
    check("replication-needs-versioning", code_of(s3.put_bucket_replication, Bucket=cb, ReplicationConfiguration=repl)
          == "InvalidRequest")
    s3.put_bucket_versioning(Bucket=cb, VersioningConfiguration={"Status": "Enabled"})
    check("replication-unknown-target", code_of(s3.put_bucket_replication, Bucket=cb, ReplicationConfiguration=repl) != "OK")


@case
def bucket_config_operations():
    """The bucket configuration operations on s3s: the answers and the 4xx codes of policy (and its status), CORS, lifecycle,
    object lock, encryption, notification and replication."""
    cb = B + "-cfg"
    s3.create_bucket(Bucket=cb)
    policy_cases(cb)
    cors_cases(cb)
    lifecycle_cases(cb)
    lock_and_encryption_cases(cb)
    notification_and_replication_cases(cb)


def error_of(fn):
    """The error code and HTTP status of a call that must fail (None, 0 when it succeeded)."""
    try:
        fn()
    except ClientError as e:
        return e.response["Error"]["Code"], e.response["ResponseMetadata"]["HTTPStatusCode"]
    return None, 0


@case
def delete_object_versions_and_markers():
    """DeleteObject: delete markers, version ids, the null version, a missing key, conditional delete."""
    vb = B + "-del"
    s3.create_bucket(Bucket=vb)
    s3.put_bucket_versioning(Bucket=vb, VersioningConfiguration={"Status": "Enabled"})
    v1 = s3.put_object(Bucket=vb, Key="d/k", Body=b"1")["VersionId"]
    v2 = s3.put_object(Bucket=vb, Key="d/k", Body=b"2")["VersionId"]
    dm = s3.delete_object(Bucket=vb, Key="d/k")
    check("delete-creates-marker", dm.get("DeleteMarker") is True and dm.get("VersionId") and dm["ResponseMetadata"]["HTTPStatusCode"] == 204, dm)
    check("delete-marker-hides-object", error_of(lambda: s3.get_object(Bucket=vb, Key="d/k"))[1] == 404)
    listed = s3.list_object_versions(Bucket=vb, Prefix="d/k")
    check("delete-marker-listed", [m["VersionId"] for m in listed.get("DeleteMarkers", [])] == [dm["VersionId"]], listed)
    gone = s3.delete_object(Bucket=vb, Key="d/k", VersionId=dm["VersionId"])
    check("delete-marker-removed", gone.get("DeleteMarker") is True and gone.get("VersionId") == dm["VersionId"], gone)
    check("object-visible-again", s3.get_object(Bucket=vb, Key="d/k")["Body"].read() == b"2")
    purged = s3.delete_object(Bucket=vb, Key="d/k", VersionId=v1)
    check("delete-version-echoes-id", purged.get("VersionId") == v1 and "DeleteMarker" not in purged, purged)
    check("delete-version-gone", error_of(lambda: s3.get_object(Bucket=vb, Key="d/k", VersionId=v1))[1] == 404)
    missing = s3.delete_object(Bucket=vb, Key="d/never-there", VersionId=v2.replace(v2[0], "0" if v2[0] != "0" else "1", 1))
    check("delete-missing-version-204", missing["ResponseMetadata"]["HTTPStatusCode"] == 204, missing)
    check("delete-bad-version-id", error_of(lambda: s3.delete_object(Bucket=vb, Key="d/k", VersionId="not-a-uuid"))[1] == 400)
    check("delete-missing-key-204", s3.delete_object(Bucket=vb, Key="d/none")["ResponseMetadata"]["HTTPStatusCode"] == 204)
    check("delete-missing-bucket", error_of(lambda: s3.delete_object(Bucket=B + "-nobucket", Key="k"))[0] == "NoSuchBucket")
    s3.put_object(Bucket=B, Key="d/cond", Body=b"conditional")
    cond = s3.head_object(Bucket=B, Key="d/cond")["ETag"]
    try:
        wrong = error_of(lambda: s3.delete_object(Bucket=B, Key="d/cond", IfMatch='"00000000000000000000000000000000"'))
        check("delete-if-match-mismatch", wrong[1] == 412, wrong)
        s3.delete_object(Bucket=B, Key="d/cond", IfMatch=cond)
        check("delete-if-match-match", error_of(lambda: s3.head_object(Bucket=B, Key="d/cond"))[1] == 404)
    except Exception as e:  # noqa: BLE001 - boto3 too old for IfMatch on delete
        if "IfMatch" not in str(e):
            raise


@case
def delete_objects_quiet_errors_and_versions():
    """DeleteObjects: Deleted and Error entries, quiet mode, versions, a bad version id, the 1000 limit."""
    vb = B + "-delm"
    s3.create_bucket(Bucket=vb)
    s3.put_bucket_versioning(Bucket=vb, VersioningConfiguration={"Status": "Enabled"})
    ids = {k: s3.put_object(Bucket=vb, Key=k, Body=b"x")["VersionId"] for k in ("a", "b", "c")}
    r = s3.delete_objects(Bucket=vb, Delete={"Objects": [{"Key": "a"}, {"Key": "never"}, {"Key": "a"}]})
    marks = [d for d in r.get("Deleted", []) if d.get("DeleteMarker")]
    check("delete-objects-markers", len(r.get("Deleted", [])) == 3 and len(marks) == 3 and not r.get("Errors"), r)
    check("delete-objects-duplicate-same-answer", r["Deleted"][0] == r["Deleted"][2], r)
    r = s3.delete_objects(Bucket=vb, Delete={"Objects": [{"Key": "b", "VersionId": ids["b"]}], "Quiet": True})
    check("delete-objects-quiet", not r.get("Deleted") and not r.get("Errors"), r)
    check("delete-objects-quiet-removed", error_of(lambda: s3.get_object(Bucket=vb, Key="b", VersionId=ids["b"]))[1] == 404)
    r = s3.delete_objects(Bucket=vb, Delete={"Objects": [{"Key": "c", "VersionId": "bad-version"}, {"Key": "c", "VersionId": ids["c"]}]})
    errs = r.get("Errors", [])
    check("delete-objects-bad-version-entry", len(errs) == 1 and errs[0]["Code"] == "NoSuchVersion" and errs[0]["VersionId"] == "bad-version", r)
    check("delete-objects-good-version-entry", [d["VersionId"] for d in r.get("Deleted", [])] == [ids["c"]], r)
    code, status = error_of(lambda: s3.delete_objects(Bucket=vb, Delete={"Objects": [{"Key": f"k{i}"} for i in range(1001)]}))
    check("delete-objects-1001-malformed", (code, status) == ("MalformedXML", 400), (code, status))
    check("delete-objects-missing-bucket", error_of(lambda: s3.delete_objects(Bucket=B + "-nobucket", Delete={"Objects": [{"Key": "a"}]}))[0] == "NoSuchBucket")


@case
def object_lock_retention_and_legal_hold():
    """Retention and legal hold round trips, the refusals of delete under lock, the governance bypass, DeleteObjects errors."""
    import datetime as dt
    lb = B + "-lockrt"
    s3.create_bucket(Bucket=lb, ObjectLockEnabledForBucket=True)
    until = dt.datetime.now(dt.timezone.utc) + dt.timedelta(days=1)
    gov = s3.put_object(Bucket=lb, Key="gov", Body=b"1")["VersionId"]
    s3.put_object_retention(Bucket=lb, Key="gov", VersionId=gov, Retention={"Mode": "GOVERNANCE", "RetainUntilDate": until})
    ret = s3.get_object_retention(Bucket=lb, Key="gov", VersionId=gov)["Retention"]
    check("retention-roundtrip", ret["Mode"] == "GOVERNANCE" and abs((ret["RetainUntilDate"] - until).total_seconds()) < 2, ret)
    check("retention-blocks-delete", error_of(lambda: s3.delete_object(Bucket=lb, Key="gov", VersionId=gov))[1] == 400)
    r = s3.delete_objects(Bucket=lb, Delete={"Objects": [{"Key": "gov", "VersionId": gov}]})
    check("retention-blocks-delete-objects", [e["Code"] for e in r.get("Errors", [])] == ["InvalidRequest"] and not r.get("Deleted"), r.get("Errors"))
    shorter = until - dt.timedelta(hours=2)
    check("governance-shorten-refused", error_of(lambda: s3.put_object_retention(Bucket=lb, Key="gov", VersionId=gov, Retention={"Mode": "GOVERNANCE", "RetainUntilDate": shorter}))[1] == 400)
    s3.put_object_retention(Bucket=lb, Key="gov", VersionId=gov, BypassGovernanceRetention=True, Retention={"Mode": "GOVERNANCE", "RetainUntilDate": shorter})
    ok("governance-shorten-bypass")
    comp = s3.put_object(Bucket=lb, Key="comp", Body=b"1")["VersionId"]
    s3.put_object_retention(Bucket=lb, Key="comp", VersionId=comp, Retention={"Mode": "COMPLIANCE", "RetainUntilDate": until})
    check("compliance-blocks-delete-even-with-bypass", error_of(lambda: s3.delete_object(Bucket=lb, Key="comp", VersionId=comp, BypassGovernanceRetention=True))[1] == 400)
    hold = s3.put_object(Bucket=lb, Key="hold", Body=b"1")["VersionId"]
    s3.put_object_legal_hold(Bucket=lb, Key="hold", VersionId=hold, LegalHold={"Status": "ON"})
    check("legal-hold-roundtrip", s3.get_object_legal_hold(Bucket=lb, Key="hold", VersionId=hold)["LegalHold"]["Status"] == "ON")
    check("legal-hold-blocks-delete", error_of(lambda: s3.delete_object(Bucket=lb, Key="hold", VersionId=hold))[1] == 400)
    s3.put_object_legal_hold(Bucket=lb, Key="hold", VersionId=hold, LegalHold={"Status": "OFF"})
    check("legal-hold-off-roundtrip", s3.get_object_legal_hold(Bucket=lb, Key="hold", VersionId=hold)["LegalHold"]["Status"] == "OFF")
    s3.delete_object(Bucket=lb, Key="hold", VersionId=hold)
    ok("legal-hold-off-allows-delete")
    plain = s3.put_object(Bucket=lb, Key="plain", Body=b"1")["VersionId"]
    check("no-retention-answers-404", error_of(lambda: s3.get_object_retention(Bucket=lb, Key="plain", VersionId=plain))[0] == "NoSuchObjectLockConfiguration")
    check("no-legal-hold-answers-404", error_of(lambda: s3.get_object_legal_hold(Bucket=lb, Key="plain", VersionId=plain))[0] == "NoSuchObjectLockConfiguration")
    check("lock-ops-on-plain-bucket", error_of(lambda: s3.put_object_retention(Bucket=B, Key="d/k", Retention={"Mode": "GOVERNANCE", "RetainUntilDate": until}))[1] == 400)
    check("past-retention-refused", error_of(lambda: s3.put_object_retention(Bucket=lb, Key="plain", VersionId=plain, Retention={"Mode": "GOVERNANCE", "RetainUntilDate": dt.datetime(2001, 1, 1, tzinfo=dt.timezone.utc)}))[1] == 400)
    s3.delete_object(Bucket=lb, Key="gov", VersionId=gov, BypassGovernanceRetention=True)
    ok("governance-bypass-delete")
    r = s3.delete_objects(Bucket=lb, BypassGovernanceRetention=True, Delete={"Objects": [{"Key": "plain", "VersionId": plain}]})
    check("delete-objects-unlocked-version", [d["VersionId"] for d in r.get("Deleted", [])] == [plain] and not r.get("Errors"), r)


@case
def object_tagging_roundtrip_and_acl():
    """Object tagging (sorted answer, versions, validation, missing key) and the dummy object ACL."""
    s3.put_object(Bucket=B, Key="tg/k", Body=b"1")
    s3.put_object_tagging(Bucket=B, Key="tg/k", Tagging={"TagSet": [{"Key": "b", "Value": "2"}, {"Key": "a", "Value": "1"}]})
    check("tagging-roundtrip-sorted", s3.get_object_tagging(Bucket=B, Key="tg/k")["TagSet"] == [{"Key": "a", "Value": "1"}, {"Key": "b", "Value": "2"}])
    check("tagging-count-header", s3.head_object(Bucket=B, Key="tg/k")["TagCount"] == 2)
    check("tagging-too-many", error_of(lambda: s3.put_object_tagging(Bucket=B, Key="tg/k", Tagging={"TagSet": [{"Key": f"k{i}", "Value": "v"} for i in range(11)]}))[1] == 400)
    check("tagging-bad-key", error_of(lambda: s3.put_object_tagging(Bucket=B, Key="tg/k", Tagging={"TagSet": [{"Key": "bad#key", "Value": "v"}]}))[0] == "InvalidTag")
    check("tagging-duplicate-key", error_of(lambda: s3.put_object_tagging(Bucket=B, Key="tg/k", Tagging={"TagSet": [{"Key": "a", "Value": "1"}, {"Key": "a", "Value": "2"}]}))[0] == "InvalidTag")
    check("tagging-missing-key", error_of(lambda: s3.get_object_tagging(Bucket=B, Key="tg/none"))[0] == "NoSuchKey")
    check("tagging-put-missing-key", error_of(lambda: s3.put_object_tagging(Bucket=B, Key="tg/none", Tagging={"TagSet": [{"Key": "a", "Value": "1"}]}))[0] == "NoSuchKey")
    d = s3.delete_object_tagging(Bucket=B, Key="tg/k")
    check("tagging-delete-204", d["ResponseMetadata"]["HTTPStatusCode"] == 204, d)
    check("tagging-deleted", s3.get_object_tagging(Bucket=B, Key="tg/k")["TagSet"] == [])
    vb = B + "-del"
    v1 = s3.put_object(Bucket=vb, Key="tg/v", Body=b"1")["VersionId"]
    v2 = s3.put_object(Bucket=vb, Key="tg/v", Body=b"2")["VersionId"]
    put = s3.put_object_tagging(Bucket=vb, Key="tg/v", VersionId=v1, Tagging={"TagSet": [{"Key": "ver", "Value": "one"}]})
    check("tagging-version-echoed", put.get("VersionId") == v1, put)
    got = s3.get_object_tagging(Bucket=vb, Key="tg/v", VersionId=v1)
    check("tagging-version-roundtrip", got.get("VersionId") == v1 and got["TagSet"] == [{"Key": "ver", "Value": "one"}], got)
    check("tagging-other-version-untouched", s3.get_object_tagging(Bucket=vb, Key="tg/v", VersionId=v2)["TagSet"] == [])
    acl = s3.get_object_acl(Bucket=B, Key="tg/k")
    check("object-acl-full-control", [g["Permission"] for g in acl["Grants"]] == ["FULL_CONTROL"], acl)
    s3.put_object_acl(Bucket=B, Key="tg/k", ACL="private")
    ok("object-acl-private-accepted")
    check("object-acl-public-read-refused", error_of(lambda: s3.put_object_acl(Bucket=B, Key="tg/k", ACL="public-read"))[1] == 501)
    check("object-acl-missing-key", error_of(lambda: s3.get_object_acl(Bucket=B, Key="tg/none"))[0] == "NoSuchKey")


@case
def put_with_version_id_query():
    """A replication target is written with PUT ?versionId=<id>: the write path of s3s serves the shape (a caller that is
    not a trusted replication peer is refused, never answered with a routing error of the old router)."""
    vb = B + "-vq"
    s3.create_bucket(Bucket=vb)
    s3.put_bucket_versioning(Bucket=vb, VersioningConfiguration={"Status": "Enabled"})
    def add_query(params, **_):
        params["url"] += ("&" if "?" in params["url"] else "?") + "versionId=00000000-0000-0000-0000-000000000001"
    s3.meta.events.register("before-call.s3.PutObject", add_query)
    try:
        code, status = error_of(lambda: s3.put_object(Bucket=vb, Key="vq/k", Body=b"x"))
    finally:
        s3.meta.events.unregister("before-call.s3.PutObject", add_query)
    check("put-version-id-query-is-an-access-decision", (code, status) in (("AccessDenied", 403), (None, 0)), (code, status))


@case
def dropped_extensions_are_plain_s3():
    """The snowball extract, the zip archive reads, the GetObject lambda and the metadata listing flag are not part of the
    S3 surface: the same requests are answered like an ordinary PutObject / GetObject / HeadObject."""
    import io, tarfile, zipfile
    tar = io.BytesIO()
    with tarfile.open(fileobj=tar, mode="w") as t:
        info = tarfile.TarInfo("inner/a.txt")
        info.size = 5
        t.addfile(info, io.BytesIO(b"hello"))
    s3.put_object(Bucket=B, Key="snow/pack.tar", Body=tar.getvalue(), Metadata={"snowball-auto-extract": "true"})
    check("snowball-put-is-a-plain-object", s3.get_object(Bucket=B, Key="snow/pack.tar")["Body"].read() == tar.getvalue())
    check("snowball-nothing-extracted", error_of(lambda: s3.head_object(Bucket=B, Key="snow/inner/a.txt"))[1] == 404)
    zipped = io.BytesIO()
    with zipfile.ZipFile(zipped, "w") as z:
        z.writestr("in.txt", "zipped")
    s3.put_object(Bucket=B, Key="zip/a.zip", Body=zipped.getvalue())
    def extract(params, **_):
        params["headers"]["x-s3lite-extract"] = "true"
    s3.meta.events.register("before-call.s3.GetObject", extract)
    try:
        body = s3.get_object(Bucket=B, Key="zip/a.zip")["Body"].read()
    finally:
        s3.meta.events.unregister("before-call.s3.GetObject", extract)
    check("zip-extract-header-is-ignored", body == zipped.getvalue())
    check("zip-inner-path-is-no-such-key", error_of(lambda: s3.get_object(Bucket=B, Key="zip/a.zip/in.txt"))[0] == "NoSuchKey")


@case
def cleanup():
    n = 0
    for pg in s3.get_paginator("list_objects_v2").paginate(Bucket=B):
        objs = [{"Key": o["Key"]} for o in pg.get("Contents", [])]
        if objs:
            r = s3.delete_objects(Bucket=B, Delete={"Objects": objs})
            check("bulk-delete-no-errors", not r.get("Errors"), r.get("Errors"))
            n += len(objs)
    s3.delete_bucket(Bucket=B)
    ok(f"cleanup-{n}-objects")


print(f"SUMMARY pass={RESULTS['pass']} fail={RESULTS['fail']}")
sys.exit(1 if RESULTS["fail"] else 0)
