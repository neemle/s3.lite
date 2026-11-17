"""Listing and bucket scenarios of the live smoke suite (boto3 + raw HTTP): ListObjects v1 and v2 (prefix, delimiter, paging of
2500 keys, start-after, fetch-owner, url encoding, argument errors), ListObjectVersions (delete markers, markers), an anonymous
listing under a bucket policy, ListBuckets, the bucket lifecycle (create with object lock, head, delete) and the bucket
sub-resources (location, versioning, tagging, ACL, website, accelerate, request payment, logging, policy status).
Env: EP, AK, SK. Args: [cases...] (default all). Prints PASS/FAIL lines and a SUMMARY; exit code 1 when anything failed."""
import hashlib, json, os, sys, time, traceback
from concurrent.futures import ThreadPoolExecutor
import boto3, requests
from botocore.auth import S3SigV4Auth, SigV4Auth
from botocore.awsrequest import AWSRequest
from botocore.config import Config
from botocore.credentials import Credentials
from botocore.exceptions import ClientError

EP, AK, SK = os.environ["EP"], os.environ["AK"], os.environ["SK"]
RESULTS = {"pass": 0, "fail": 0}
CASES = set(sys.argv[1:])


def client():
    cfg = Config(signature_version="s3v4", retries={"max_attempts": 1}, s3={"addressing_style": "path"},
                 request_checksum_calculation="when_required", response_checksum_validation="when_required")
    return boto3.client("s3", endpoint_url=EP, aws_access_key_id=AK, aws_secret_access_key=SK, region_name="us-east-1", config=cfg)


s3 = client()
RUN = str(int(time.time()))


def ok(name):
    RESULTS["pass"] += 1
    print("PASS", name, flush=True)


def bad(name, why):
    RESULTS["fail"] += 1
    print("FAIL", name, "::", str(why)[:300].replace("\n", " "), flush=True)


def check(name, cond, why=""):
    ok(name) if cond else bad(name, why)


def case(fn):
    if CASES and fn.__name__ not in CASES:
        return fn
    try:
        fn()
    except Exception as e:  # noqa: BLE001
        bad(fn.__name__, f"{type(e).__name__}: {e} {traceback.format_exc().splitlines()[-3:]}")
    return fn


def answer(fn, **kw):
    """(error code, HTTP status) of a call that must fail, ('', 200) when it succeeds."""
    try:
        fn(**kw)
        return "", 200
    except ClientError as e:
        return e.response["Error"]["Code"], e.response["ResponseMetadata"]["HTTPStatusCode"]


def signed(method, url, data=b""):
    """A SigV4-signed raw request (no parameter the SDK adds on its own, such as the default encoding-type)."""
    req = AWSRequest(method=method, url=url, data=data)
    S3SigV4Auth(Credentials(AK, SK), "s3", "us-east-1").add_auth(req)
    return requests.request(method, url, data=data, headers=dict(req.headers))


def with_query(operation, extra):
    """A client that appends `extra` to the query of every `operation` request (signed with it)."""
    c = client()
    c.meta.events.register(f"before-call.s3.{operation}", lambda params, **kw: params.update(url=params["url"] + ("&" if "?" in params["url"] else "?") + extra))
    return c


def fresh(suffix, **kw):
    name = f"lb-{RUN}-{suffix}"
    s3.create_bucket(Bucket=name, **kw)
    return name


def put_many(bucket, keys):
    with ThreadPoolExecutor(16) as pool:
        list(pool.map(lambda k: s3.put_object(Bucket=bucket, Key=k, Body=b"x"), keys))


def pages_v2(bucket, **kw):
    """Every page of a ListObjectsV2 walk with explicit continuation tokens."""
    out, token = [], None
    while True:
        extra = {"ContinuationToken": token} if token else {}
        page = s3.list_objects_v2(Bucket=bucket, **kw, **extra)
        out.append(page)
        if not page["IsTruncated"]:
            return out
        token = page["NextContinuationToken"]


@case
def list_v2_paging():
    b = fresh("page")
    keys = [f"k/{i:05d}" for i in range(2500)]
    put_many(b, keys)
    pages = pages_v2(b, Prefix="k/")
    check("v2-three-pages", [p["KeyCount"] for p in pages] == [1000, 1000, 500], [p["KeyCount"] for p in pages])
    got = [o["Key"] for p in pages for o in p.get("Contents", [])]
    check("v2-order-and-completeness", got == keys, f"{len(got)} keys")
    check("v2-echo", pages[0]["Name"] == b and pages[0]["Prefix"] == "k/" and pages[0]["MaxKeys"] == 1000, pages[0])
    check("v2-token-only-while-truncated", "NextContinuationToken" not in pages[-1] and "NextContinuationToken" in pages[0])
    check("v2-no-owner-by-default", all("Owner" not in o for o in pages[0]["Contents"]), pages[0]["Contents"][0])
    small = pages_v2(b, Prefix="k/", MaxKeys=700)
    check("v2-max-keys-700", [p["KeyCount"] for p in small] == [700, 700, 700, 400], [p["KeyCount"] for p in small])
    after = s3.list_objects_v2(Bucket=b, Prefix="k/", StartAfter="k/02497")
    check("v2-start-after", [o["Key"] for o in after["Contents"]] == ["k/02498", "k/02499"] and after["StartAfter"] == "k/02497", after)
    owned = s3.list_objects_v2(Bucket=b, Prefix="k/", MaxKeys=2, FetchOwner=True)
    check("v2-fetch-owner", all(o.get("Owner", {}).get("ID") for o in owned["Contents"]), owned["Contents"])
    first = s3.list_objects_v2(Bucket=b, Prefix="k/", MaxKeys=1)["Contents"][0]
    check("v2-object-shape", first["Size"] == 1 and first["StorageClass"] == "STANDARD" and first["ETag"].startswith('"'), first)
    zero = s3.list_objects_v2(Bucket=b, Prefix="k/", MaxKeys=0)
    check("v2-max-keys-zero", zero["KeyCount"] == 0 and not zero.get("Contents"), zero)
    v1 = []
    marker, truncated = "", True
    while truncated:
        page = s3.list_objects(Bucket=b, Prefix="k/", Marker=marker)
        v1 += [o["Key"] for o in page.get("Contents", [])]
        truncated = page["IsTruncated"]
        marker = page.get("NextMarker") or (page["Contents"][-1]["Key"] if truncated else "")
    check("v1-marker-paging", v1 == keys, f"{len(v1)} keys")
    v1_page = s3.list_objects(Bucket=b, Prefix="k/", MaxKeys=3)
    check("v1-owner-and-marker", v1_page["Contents"][0]["Owner"]["ID"] and v1_page["Marker"] == "" and v1_page["IsTruncated"], v1_page)
    pg = s3.get_paginator("list_objects_v2").paginate(Bucket=b, Prefix="k/", PaginationConfig={"PageSize": 900})
    check("v2-paginator", sum(p["KeyCount"] for p in pg) == 2500)


@case
def list_prefix_delimiter():
    b = fresh("delim")
    keys = ["a/1", "a/2", "b/x/1", "b/x/2", "b/y", "c", "d/e/f/g"] + [f"p/{i:02d}/f" for i in range(30)]
    put_many(b, keys)
    top = s3.list_objects_v2(Bucket=b, Delimiter="/")
    check("delim-top-prefixes", [p["Prefix"] for p in top["CommonPrefixes"]] == ["a/", "b/", "d/", "p/"], top["CommonPrefixes"])
    check("delim-top-contents", [o["Key"] for o in top["Contents"]] == ["c"] and top["KeyCount"] == 5 and top["Delimiter"] == "/", top)
    sub = s3.list_objects_v2(Bucket=b, Prefix="b/", Delimiter="/")
    check("delim-sub", [p["Prefix"] for p in sub["CommonPrefixes"]] == ["b/x/"] and [o["Key"] for o in sub["Contents"]] == ["b/y"], sub)
    pages = pages_v2(b, Prefix="p/", Delimiter="/", MaxKeys=7)
    got = [p["Prefix"] for page in pages for p in page.get("CommonPrefixes", [])]
    check("delim-paged-prefixes", got == [f"p/{i:02d}/" for i in range(30)] and len(pages) == 5, f"{len(got)} in {len(pages)} pages")
    odd = s3.list_objects(Bucket=b, Prefix="d/", Delimiter="e/")
    check("delim-multichar", [p["Prefix"] for p in odd["CommonPrefixes"]] == ["d/e/"], odd)
    none = s3.list_objects_v2(Bucket=b, Prefix="zzz/")
    check("prefix-no-match", none["KeyCount"] == 0 and not none["IsTruncated"], none)


@case
def list_encoding():
    b = fresh("enc")
    keys = ["sp ace/ü+x", "plain", "pct%41/a&b=c", "tab\tkey"]
    put_many(b, keys)
    got = [o["Key"] for o in s3.list_objects_v2(Bucket=b)["Contents"]]  # the SDK asks for url encoding and decodes
    check("encoding-roundtrip", sorted(got) == sorted(keys), got)
    explicit = [o["Key"] for o in s3.list_objects_v2(Bucket=b, EncodingType="url")["Contents"]]
    check("encoding-explicit-keys-stay-encoded", sorted(explicit) == sorted(["sp+ace/%C3%BC%2Bx", "plain", "pct%2541/a%26b%3Dc", "tab%09key"]), explicit)
    body = signed("GET", f"{EP}/{b}?list-type=2&prefix=sp%20ace%2F&encoding-type=url").text
    check("encoding-raw-xml", "<EncodingType>url</EncodingType>" in body and "sp+ace/%C3%BC%2Bx" in body and "<Prefix>sp+ace/</Prefix>" in body, body)
    plain = signed("GET", f"{EP}/{b}?list-type=2&prefix=sp%20ace%2F").text
    check("no-encoding-raw-xml", "<Key>sp ace/ü+x</Key>" in plain and "EncodingType" not in plain, plain)
    v1 = s3.list_objects(Bucket=b, Prefix="pct")
    check("encoding-v1", [o["Key"] for o in v1["Contents"]] == ["pct%41/a&b=c"], v1)
    ver = s3.list_object_versions(Bucket=b, Prefix="sp ace/")
    check("encoding-versions", [v["Key"] for v in ver["Versions"]] == ["sp ace/ü+x"], ver)


@case
def list_argument_errors():
    b = fresh("args")
    s3.put_object(Bucket=b, Key="k", Body=b"x")
    check("max-keys-negative", answer(s3.list_objects_v2, Bucket=b, MaxKeys=-1)[1] == 400, answer(s3.list_objects_v2, Bucket=b, MaxKeys=-1))
    check("encoding-invalid", answer(s3.list_objects_v2, Bucket=b, EncodingType="base64")[1] == 400)
    check("token-not-base64", answer(s3.list_objects_v2, Bucket=b, ContinuationToken="!!!")[0] == "InvalidArgument")
    check("marker-outside-prefix", answer(s3.list_objects, Bucket=b, Prefix="a/", Marker="b")[1] == 501, answer(s3.list_objects, Bucket=b, Prefix="a/", Marker="b"))
    check("missing-bucket-v2", answer(s3.list_objects_v2, Bucket=b + "-none")[0] == "NoSuchBucket")
    check("missing-bucket-v1", answer(s3.list_objects, Bucket=b + "-none") == ("NoSuchBucket", 404))
    check("missing-bucket-versions", answer(s3.list_object_versions, Bucket=b + "-none") == ("NoSuchBucket", 404))
    bad_number = with_query("ListObjectsV2", "max-keys=abc")
    check("max-keys-not-a-number", answer(bad_number.list_objects_v2, Bucket=b)[1] == 400, answer(bad_number.list_objects_v2, Bucket=b))
    ignored = with_query("ListObjectsV2", "metadata=true")
    check("metadata-parameter-ignored", [o["Key"] for o in ignored.list_objects_v2(Bucket=b)["Contents"]] == ["k"])


@case
def list_versions():
    b = fresh("ver")
    s3.put_object(Bucket=b, Key="plain", Body=b"before versioning")
    s3.put_bucket_versioning(Bucket=b, VersioningConfiguration={"Status": "Enabled"})
    first = s3.put_object(Bucket=b, Key="v", Body=b"1")["VersionId"]
    second = s3.put_object(Bucket=b, Key="v", Body=b"22")["VersionId"]
    marker = s3.delete_object(Bucket=b, Key="v")["VersionId"]
    s3.put_object(Bucket=b, Key="w/x", Body=b"3")
    res = s3.list_object_versions(Bucket=b)
    versions = {(v["Key"], v["VersionId"]): v for v in res["Versions"]}
    check("versions-count", len(res["Versions"]) == 4 and len(res["DeleteMarkers"]) == 1, (len(res["Versions"]), len(res.get("DeleteMarkers", []))))
    check("versions-null-id", ("plain", "null") in versions and versions[("plain", "null")]["IsLatest"], list(versions))
    check("versions-latest-flags", not versions[("v", first)]["IsLatest"] and not versions[("v", second)]["IsLatest"])
    dm = res["DeleteMarkers"][0]
    check("delete-marker", dm["Key"] == "v" and dm["VersionId"] == marker and dm["IsLatest"] and dm["Owner"]["ID"], dm)
    check("versions-shape", versions[("v", second)]["Size"] == 2 and versions[("v", second)]["Owner"]["ID"] and versions[("v", second)]["ETag"], versions[("v", second)])
    check("versions-echo", res["Name"] == b and res["MaxKeys"] == 1000 and not res["IsTruncated"], res)
    walked, key_marker, version_marker = [], None, None
    for _ in range(10):
        extra = {}
        if key_marker is not None:
            extra = {"KeyMarker": key_marker, "VersionIdMarker": version_marker}
        page = s3.list_object_versions(Bucket=b, MaxKeys=2, **extra)
        walked += [(v["Key"], v["VersionId"]) for v in page.get("Versions", [])] + [(d["Key"], d["VersionId"]) for d in page.get("DeleteMarkers", [])]
        if not page["IsTruncated"]:
            break
        key_marker, version_marker = page["NextKeyMarker"], page["NextVersionIdMarker"]
    check("versions-paging-covers-all", len(set(walked)) == 5 and len(walked) == 5, walked)
    sub = s3.list_object_versions(Bucket=b, Prefix="w/", Delimiter="/")
    check("versions-prefix", [v["Key"] for v in sub["Versions"]] == ["w/x"], sub)
    top = s3.list_object_versions(Bucket=b, Delimiter="/")
    check("versions-delimiter", [p["Prefix"] for p in top["CommonPrefixes"]] == ["w/"], top)
    s3.delete_object(Bucket=b, Key="v", VersionId=marker)
    after = s3.list_object_versions(Bucket=b, Prefix="v")
    check("marker-removed-latest-restored", not after.get("DeleteMarkers") and sorted(v["IsLatest"] for v in after["Versions"]) == [False, True], after)
    plain = fresh("ver-plain")
    s3.put_object(Bucket=plain, Key="n", Body=b"x")
    only = s3.list_object_versions(Bucket=plain)
    check("unversioned-bucket-lists-null", [(v["Key"], v["VersionId"]) for v in only["Versions"]] == [("n", "null")], only)


@case
def list_anonymous_policy():
    b = fresh("anon")
    s3.put_object(Bucket=b, Key="pub/a", Body=b"x")
    urls = {"v2": f"{EP}/{b}?list-type=2", "v1": f"{EP}/{b}", "versions": f"{EP}/{b}?versions"}
    for name, url in urls.items():
        check(f"anon-{name}-denied-without-policy", requests.get(url).status_code == 403, requests.get(url).status_code)
    policy = {"Version": "2012-10-17", "Statement": [{"Effect": "Allow", "Principal": "*", "Action": "s3:ListBucket",
                                                      "Resource": f"arn:aws:s3:::{b}", "Condition": {"StringLike": {"s3:prefix": "pub/*"}}}]}
    s3.put_bucket_policy(Bucket=b, Policy=json.dumps(policy))
    r = requests.get(f"{EP}/{b}?list-type=2&prefix=pub/")
    check("anon-v2-prefix-allowed", r.status_code == 200 and "<Key>pub/a</Key>" in r.text, f"{r.status_code} {r.text[:200]}")
    check("anon-v2-other-prefix-denied", requests.get(f"{EP}/{b}?list-type=2&prefix=x/").status_code == 403)
    check("anon-v1-allowed", requests.get(f"{EP}/{b}?prefix=pub/").status_code == 200)
    policy["Statement"][0].pop("Condition")
    s3.put_bucket_policy(Bucket=b, Policy=json.dumps(policy))
    for name, url in urls.items():
        r = requests.get(url)
        check(f"anon-{name}-allowed", r.status_code == 200, f"{r.status_code} {r.text[:200]}")
    check("anon-head-bucket-allowed-by-list", requests.head(f"{EP}/{b}").status_code == 200)
    check("anon-list-buckets-denied", requests.get(f"{EP}/").status_code == 403)
    check("anon-put-denied", requests.put(f"{EP}/{b}/o", data=b"x").status_code == 403)
    s3.delete_bucket_policy(Bucket=b)
    check("anon-denied-again", requests.get(f"{EP}/{b}?list-type=2").status_code == 403)


@case
def bucket_lifecycle():
    b = fresh("life")
    check("create-again-owned-by-you", answer(s3.create_bucket, Bucket=b) == ("BucketAlreadyOwnedByYou", 409), answer(s3.create_bucket, Bucket=b))
    head = s3.head_bucket(Bucket=b)
    check("head-bucket-region", head["ResponseMetadata"]["HTTPHeaders"].get("x-amz-bucket-region"), head["ResponseMetadata"]["HTTPHeaders"])
    check("head-bucket-missing", answer(s3.head_bucket, Bucket=b + "-none")[1] == 404)
    check("create-invalid-name", answer(s3.create_bucket, Bucket="ab")[1] == 400, answer(s3.create_bucket, Bucket="ab"))
    r = signed("PUT", f"{EP}/{b}-loc")
    check("create-location-header", r.status_code == 200 and r.headers.get("Location") == f"/{b}-loc", (r.status_code, dict(r.headers)))
    s3.put_object(Bucket=b, Key="o", Body=b"x")
    check("delete-not-empty", answer(s3.delete_bucket, Bucket=b) == ("BucketNotEmpty", 409), answer(s3.delete_bucket, Bucket=b))
    s3.delete_object(Bucket=b, Key="o")
    s3.delete_bucket(Bucket=b)
    check("deleted-bucket-gone", answer(s3.head_bucket, Bucket=b)[1] == 404)
    check("delete-missing", answer(s3.delete_bucket, Bucket=b) == ("NoSuchBucket", 404), answer(s3.delete_bucket, Bucket=b))
    v = fresh("life-ver")
    s3.put_bucket_versioning(Bucket=v, VersioningConfiguration={"Status": "Enabled"})
    ver = s3.put_object(Bucket=v, Key="o", Body=b"x")["VersionId"]
    s3.delete_object(Bucket=v, Key="o")
    code = answer(s3.delete_bucket, Bucket=v)
    check("delete-versioned-not-empty", code == ("BucketNotEmpty", 409), code)
    s3.delete_object(Bucket=v, Key="o", VersionId=ver)
    lock = fresh("life-lock", ObjectLockEnabledForBucket=True)
    cfg = s3.get_object_lock_configuration(Bucket=lock)["ObjectLockConfiguration"]
    check("create-with-object-lock", cfg["ObjectLockEnabled"] == "Enabled", cfg)
    check("lock-bucket-versioned", s3.get_bucket_versioning(Bucket=lock).get("Status") == "Enabled")
    code = answer(s3.put_bucket_versioning, Bucket=lock, VersioningConfiguration={"Status": "Suspended"})
    check("lock-bucket-cannot-suspend", code == ("InvalidBucketState", 400), code)


@case
def list_buckets():
    names = [fresh(f"lsb{i}") for i in range(3)]
    res = s3.list_buckets()
    listed = [x["Name"] for x in res["Buckets"]]
    check("list-buckets-contains", all(n in listed for n in names), listed)
    check("list-buckets-owner", res["Owner"]["ID"], res)
    check("list-buckets-sorted", listed == sorted(listed), listed)
    check("list-buckets-creation-date", all(x["CreationDate"] for x in res["Buckets"]))
    members = s3.meta.service_model.operation_model("ListBuckets").input_shape.members
    if "Prefix" in members:
        res = s3.list_buckets(Prefix=f"lb-{RUN}-lsb")
        check("list-buckets-prefix", [x["Name"] for x in res["Buckets"]] == sorted(names), res["Buckets"])
        seen, token = [], None
        for _ in range(5):
            extra = {"ContinuationToken": token} if token else {}
            page = s3.list_buckets(Prefix=f"lb-{RUN}-lsb", MaxBuckets=2, **extra)
            seen += [x["Name"] for x in page["Buckets"]]
            token = page.get("ContinuationToken")
            if not token:
                break
        check("list-buckets-paged", seen == sorted(names), seen)
    else:
        ok("list-buckets-paging-skipped-old-boto")
    bad_client = boto3.client("s3", endpoint_url=EP, aws_access_key_id=AK, aws_secret_access_key="wrong-secret-0123456789", region_name="us-east-1")
    check("list-buckets-bad-secret", answer(bad_client.list_buckets)[0] == "SignatureDoesNotMatch")
    check("list-buckets-anonymous", requests.get(f"{EP}/").status_code == 403)


@case
def bucket_location_versioning_tagging():
    b = fresh("cfg")
    loc = s3.get_bucket_location(Bucket=b)
    check("location", loc.get("LocationConstraint") in (None, "", "us-east-1"), loc)
    check("location-missing", answer(s3.get_bucket_location, Bucket=b + "-none") == ("NoSuchBucket", 404))
    check("versioning-unset", "Status" not in s3.get_bucket_versioning(Bucket=b))
    s3.put_bucket_versioning(Bucket=b, VersioningConfiguration={"Status": "Enabled"})
    check("versioning-enabled", s3.get_bucket_versioning(Bucket=b)["Status"] == "Enabled")
    s3.put_bucket_versioning(Bucket=b, VersioningConfiguration={"Status": "Suspended"})
    check("versioning-suspended", s3.get_bucket_versioning(Bucket=b)["Status"] == "Suspended")
    raw = signed("PUT", f"{EP}/{b}?versioning", b"<VersioningConfiguration><Status>Bogus</Status></VersioningConfiguration>")
    check("versioning-invalid-status-rejected", raw.status_code == 400, raw.status_code)
    check("versioning-missing-bucket", answer(s3.get_bucket_versioning, Bucket=b + "-none")[0] == "NoSuchBucket")
    check("tagging-none", answer(s3.get_bucket_tagging, Bucket=b) == ("NoSuchTagSet", 404), answer(s3.get_bucket_tagging, Bucket=b))
    s3.put_bucket_tagging(Bucket=b, Tagging={"TagSet": [{"Key": "env", "Value": "test"}, {"Key": "team", "Value": "a b"}]})
    got = {t["Key"]: t["Value"] for t in s3.get_bucket_tagging(Bucket=b)["TagSet"]}
    check("tagging-roundtrip", got == {"env": "test", "team": "a b"}, got)
    s3.put_bucket_tagging(Bucket=b, Tagging={"TagSet": [{"Key": "only", "Value": ""}]})
    check("tagging-replaced", [t["Key"] for t in s3.get_bucket_tagging(Bucket=b)["TagSet"]] == ["only"])
    dup = answer(s3.put_bucket_tagging, Bucket=b, Tagging={"TagSet": [{"Key": "k", "Value": "1"}, {"Key": "k", "Value": "2"}]})
    check("tagging-duplicate-key-rejected", dup[1] == 400, dup)
    many = answer(s3.put_bucket_tagging, Bucket=b, Tagging={"TagSet": [{"Key": f"k{i}", "Value": "v"} for i in range(51)]})
    check("tagging-51-rejected", many[1] == 400, many)
    check("tagging-missing-bucket", answer(s3.put_bucket_tagging, Bucket=b + "-none", Tagging={"TagSet": []})[0] == "NoSuchBucket")
    s3.delete_bucket_tagging(Bucket=b)
    check("tagging-deleted", answer(s3.get_bucket_tagging, Bucket=b)[0] == "NoSuchTagSet")


@case
def bucket_dummies():
    b = fresh("dummy")
    acl = s3.get_bucket_acl(Bucket=b)
    check("acl-owner-full-control", acl["Owner"]["ID"] and [g["Permission"] for g in acl["Grants"]] == ["FULL_CONTROL"], acl)
    s3.put_bucket_acl(Bucket=b, ACL="private")
    ok("acl-put-private")
    check("acl-public-read-not-implemented", answer(s3.put_bucket_acl, Bucket=b, ACL="public-read")[1] == 501)
    s3.put_bucket_acl(Bucket=b, AccessControlPolicy={"Owner": acl["Owner"], "Grants": acl["Grants"]})
    ok("acl-put-document-full-control")
    check("acl-missing-bucket", answer(s3.get_bucket_acl, Bucket=b + "-none")[0] == "NoSuchBucket")
    s3.put_object(Bucket=b, Key="o", Body=b"x")
    oacl = s3.get_object_acl(Bucket=b, Key="o")
    check("object-acl", [g["Permission"] for g in oacl["Grants"]] == ["FULL_CONTROL"], oacl)
    s3.put_object_acl(Bucket=b, Key="o", ACL="private")
    ok("object-acl-put-private")
    check("object-acl-missing-key", answer(s3.get_object_acl, Bucket=b, Key="none")[0] == "NoSuchKey")
    check("website-none", answer(s3.get_bucket_website, Bucket=b) == ("NoSuchWebsiteConfiguration", 404), answer(s3.get_bucket_website, Bucket=b))
    s3.delete_bucket_website(Bucket=b)
    ok("website-delete")
    s3.get_bucket_accelerate_configuration(Bucket=b)
    ok("accelerate")
    check("request-payment", s3.get_bucket_request_payment(Bucket=b)["Payer"] == "BucketOwner")
    check("logging", "LoggingEnabled" not in s3.get_bucket_logging(Bucket=b))
    check("policy-status-private", s3.get_bucket_policy_status(Bucket=b)["PolicyStatus"]["IsPublic"] is False)
    public = {"Version": "2012-10-17", "Statement": [{"Effect": "Allow", "Principal": "*", "Action": ["s3:ListBucket", "s3:PutObject"],
                                                      "Resource": [f"arn:aws:s3:::{b}", f"arn:aws:s3:::{b}/*"]}]}
    s3.put_bucket_policy(Bucket=b, Policy=json.dumps(public))
    check("policy-status-public", s3.get_bucket_policy_status(Bucket=b)["PolicyStatus"]["IsPublic"] is True)
    s3.delete_bucket_policy(Bucket=b)
    check("accelerate-missing-bucket", answer(s3.get_bucket_accelerate_configuration, Bucket=b + "-none")[0] == "NoSuchBucket")


def admin(method, path, body=None):
    """A call of the identity REST API (signed with the root credentials, plain JSON bodies)."""
    data = b"" if body is None else json.dumps(body).encode()
    req = AWSRequest(method=method, url=EP + "/api/v1" + path, data=data, headers={"x-amz-content-sha256": hashlib.sha256(data).hexdigest()})
    SigV4Auth(Credentials(AK, SK), "s3", "us-east-1").add_auth(req)
    return requests.request(method, req.url, headers=dict(req.headers), data=data, timeout=60)


def user_client(name, secret):
    return boto3.client("s3", endpoint_url=EP, aws_access_key_id=name, aws_secret_access_key=secret, region_name="us-east-1",
                        config=Config(signature_version="s3v4", retries={"max_attempts": 1}, s3={"addressing_style": "path"}))


@case
def listing_visibility():
    """A user who may only list one bucket sees that bucket in ListBuckets and nothing else; a user with no list right is refused."""
    b1, b2 = fresh("vis1"), fresh("vis2")
    users = {}
    for tag, resource in (("one", b1), ("none", "lb-nobody")):
        pol = {"Version": "2012-10-17", "Statement": [{"Effect": "Allow", "Action": ["s3:ListBucket"], "Resource": [f"arn:aws:s3:::{resource}"]}]}
        name, secret = f"lbu{tag}{RUN}", f"secret-{tag}-0123456789"
        check(f"vis-{tag}-policy", admin("PUT", f"/policies/{name}", pol).status_code == 200)
        check(f"vis-{tag}-user", admin("PUT", f"/users/{name}", {"secretKey": secret, "status": "enabled"}).status_code == 200)
        check(f"vis-{tag}-attach", admin("POST", "/policy-mappings/attach", {"policies": [name], "user": name}).status_code == 200)
        users[tag] = user_client(name, secret)
    time.sleep(1)
    one, none = users["one"], users["none"]
    check("vis-list-buckets-filtered", [x["Name"] for x in one.list_buckets()["Buckets"]] == [b1], one.list_buckets()["Buckets"])
    check("vis-list-own", one.list_objects_v2(Bucket=b1)["KeyCount"] == 0)
    check("vis-list-other-denied", answer(one.list_objects_v2, Bucket=b2) == ("AccessDenied", 403), answer(one.list_objects_v2, Bucket=b2))
    check("vis-head-by-list-right", one.head_bucket(Bucket=b1) is not None and answer(one.head_bucket, Bucket=b2)[1] == 403)
    check("vis-create-denied", answer(one.create_bucket, Bucket=f"lb-{RUN}-vis3")[0] == "AccessDenied")
    check("vis-delete-denied", answer(one.delete_bucket, Bucket=b1)[0] == "AccessDenied")
    check("vis-versions-by-list-right", one.list_object_versions(Bucket=b1)["IsTruncated"] is False)
    check("vis-tagging-denied", answer(one.put_bucket_tagging, Bucket=b1, Tagging={"TagSet": [{"Key": "a", "Value": "b"}]})[0] == "AccessDenied")
    check("vis-tagging-missing-bucket-first", answer(one.put_bucket_tagging, Bucket=b1 + "-none", Tagging={"TagSet": []})[0] == "NoSuchBucket")
    check("vis-none-list-buckets-denied", answer(none.list_buckets) == ("AccessDenied", 403), answer(none.list_buckets))
    for tag in users:
        admin("DELETE", f"/users/lbu{tag}{RUN}")
        admin("DELETE", f"/policies/lbu{tag}{RUN}")


@case
def cleanup():
    n = 0
    for bucket in s3.list_buckets()["Buckets"]:
        name = bucket["Name"]
        if not name.startswith(f"lb-{RUN}-"):
            continue
        try:
            s3.delete_bucket_policy(Bucket=name)
        except ClientError:
            pass
        for v in s3.get_paginator("list_object_versions").paginate(Bucket=name):
            for item in v.get("Versions", []) + v.get("DeleteMarkers", []):
                s3.delete_object(Bucket=name, Key=item["Key"], VersionId=item["VersionId"])
        s3.delete_bucket(Bucket=name)
        n += 1
    ok(f"cleanup-{n}-buckets")


print(f"SUMMARY pass={RESULTS['pass']} fail={RESULTS['fail']}")
sys.exit(1 if RESULTS["fail"] else 0)
