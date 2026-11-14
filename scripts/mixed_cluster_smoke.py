#!/usr/bin/env python3
"""boto3 client for scripts/mixed_cluster_smoke.sh (Go + Rust nodes in one erasure set).

usage: mixed_cluster_smoke.py <command> <endpoint> [args]
  ready                      wait until the S3 API answers (ListBuckets)
  write <tag>                write the scenario through <endpoint>; objects are named after <tag>
  verify <tag,tag,...>       read every object of those tags through <endpoint> and compare with the generated content
  list <tag,tag,...>         ListObjectsV2 / ListObjectVersions through <endpoint> must show exactly the scenario's keys
  put <bucket> <key> <size>  single PUT;   get <bucket> <key> <size>  single GET + compare
  putfail <bucket> <key> <size>  PUT must fail (write quorum lost)
  probe                      one line: what an operator sees through <endpoint> (S3 ListBuckets status, admin info peers);
                             SMOKE_CA=<ca.crt> verifies the server certificate (TLS negative phases), else SMOKE_INSECURE applies
Content is generated from the key, so any node can verify what any other node wrote. Exit code 0 = all checks passed.
"""
import hashlib
import os
import sys
import time

import boto3
from botocore.config import Config
from botocore.exceptions import ClientError

AK = "minioadmin"
SK = "minioadmin"
MB = 1024 * 1024
BUCKET = "mixbkt"
VBUCKET = "mixverbkt"


def tls_verify():
    """requests-style `verify`: the CA file of SMOKE_CA, False under SMOKE_INSECURE=1, else the default bundle."""
    return os.environ.get("SMOKE_CA") or os.environ.get("SMOKE_INSECURE") != "1"


def client(endpoint, read_timeout=120):
    return boto3.client(
        "s3", endpoint_url=endpoint, aws_access_key_id=AK, aws_secret_access_key=SK, region_name="us-east-1",
        verify=tls_verify(),
        config=Config(signature_version="s3v4", s3={"addressing_style": "path"},
                      retries={"max_attempts": 1}, connect_timeout=20, read_timeout=read_timeout))


def data(seed, size):
    out = bytearray()
    h = hashlib.sha256(seed.encode()).digest()
    while len(out) < size:
        h = hashlib.sha256(h).digest()
        out += h
    return bytes(out[:size])


def retry(fn, tries=30, delay=2):
    last = None
    for _ in range(tries):
        try:
            return fn()
        except Exception as e:  # noqa
            last = e
            time.sleep(delay)
    raise last


def ensure_bucket(s3, name, versioned=False):
    try:
        retry(lambda: s3.create_bucket(Bucket=name), tries=5)
    except ClientError as e:
        if e.response["Error"]["Code"] not in ("BucketAlreadyOwnedByYou", "BucketAlreadyExists"):
            raise
    if versioned:
        s3.put_bucket_versioning(Bucket=name, VersioningConfiguration={"Status": "Enabled"})


MP_PARTS = [5 * MB, 5 * MB, 1000]


def plain_keys(tag):
    return {"%s/small" % tag: 1024, "%s/medium" % tag: MB, "%s/large" % tag: 12 * MB + 333,
            "%s/mp" % tag: sum(MP_PARTS), "%s/copy" % tag: 1024, "%s/empty" % tag: 0}


def versioned_expect(tag):
    # key -> list of version contents (oldest first); last entry None = delete marker on top
    return {"%s/v" % tag: [("%s/v#1" % tag, 100), ("%s/v#2" % tag, 200000), ("%s/v#3" % tag, 3000)],
            "%s/gone" % tag: [("%s/gone#1" % tag, 500), None]}


def write(s3, tag):
    ensure_bucket(s3, BUCKET)
    ensure_bucket(s3, VBUCKET, versioned=True)
    for key, size in plain_keys(tag).items():
        if key.endswith("/mp"):
            up = s3.create_multipart_upload(Bucket=BUCKET, Key=key)
            parts = []
            off = 0
            full = data(key, size)
            for i, ps in enumerate(MP_PARTS, 1):
                r = s3.upload_part(Bucket=BUCKET, Key=key, UploadId=up["UploadId"], PartNumber=i, Body=full[off:off + ps])
                off += ps
                parts.append({"ETag": r["ETag"], "PartNumber": i})
            s3.complete_multipart_upload(Bucket=BUCKET, Key=key, UploadId=up["UploadId"], MultipartUpload={"Parts": parts})
        elif key.endswith("/copy"):
            s3.copy_object(Bucket=BUCKET, Key=key, CopySource={"Bucket": BUCKET, "Key": "%s/small" % tag})
        else:
            s3.put_object(Bucket=BUCKET, Key=key, Body=data(key, size), Metadata={"writer": tag})
    # object that is deleted again
    s3.put_object(Bucket=BUCKET, Key="%s/del" % tag, Body=data("del", 10))
    s3.delete_object(Bucket=BUCKET, Key="%s/del" % tag)
    for key, vers in versioned_expect(tag).items():
        for v in vers:
            if v is None:
                s3.delete_object(Bucket=VBUCKET, Key=key)
            else:
                s3.put_object(Bucket=VBUCKET, Key=key, Body=data(v[0], v[1]))
    print("OK write", tag)


def get_bytes(s3, bucket, key, **kw):
    return s3.get_object(Bucket=bucket, Key=key, **kw)["Body"].read()


def verify(s3, tags):
    for tag in tags:
        for key, size in plain_keys(tag).items():
            src = "%s/small" % tag if key.endswith("/copy") else key
            want = data(src, size)
            got = get_bytes(s3, BUCKET, key)
            assert got == want, "content mismatch %s (%d vs %d bytes)" % (key, len(got), len(want))
            h = s3.head_object(Bucket=BUCKET, Key=key)
            assert h["ContentLength"] == size, "HEAD size %s" % key
            if size > 5000:
                rng = get_bytes(s3, BUCKET, key, Range="bytes=1000-4999")
                assert rng == want[1000:5000], "range mismatch %s" % key
        h = s3.head_object(Bucket=BUCKET, Key="%s/small" % tag)
        assert h["Metadata"].get("writer") == tag, "user metadata lost for %s: %r" % (tag, h["Metadata"])
        mp = s3.head_object(Bucket=BUCKET, Key="%s/mp" % tag)
        assert mp["ETag"].strip('"').endswith("-3"), "multipart etag %s" % mp["ETag"]
        try:
            s3.head_object(Bucket=BUCKET, Key="%s/del" % tag)
            raise AssertionError("deleted object %s/del still visible" % tag)
        except ClientError as e:
            assert e.response["Error"]["Code"] in ("404", "NoSuchKey", "NotFound"), e
        # versions
        for key, vers in versioned_expect(tag).items():
            lv = [v for v in s3.list_object_versions(Bucket=VBUCKET, Prefix=key)["Versions"] if v["Key"] == key]
            dm = [v for v in s3.list_object_versions(Bucket=VBUCKET, Prefix=key).get("DeleteMarkers", []) if v["Key"] == key]
            real = [v for v in vers if v is not None]
            assert len(lv) == len(real), "%s: %d versions, want %d" % (key, len(lv), len(real))
            assert len(dm) == (1 if vers[-1] is None else 0), "%s: delete markers %d" % (key, len(dm))
            lv.sort(key=lambda v: v["LastModified"])
            for v, (seed, size) in zip(lv, real):
                got = get_bytes(s3, VBUCKET, key, VersionId=v["VersionId"])
                assert got == data(seed, size), "version content %s %s" % (key, v["VersionId"])
            if vers[-1] is None:
                try:
                    s3.get_object(Bucket=VBUCKET, Key=key)
                    raise AssertionError("%s should be hidden by a delete marker" % key)
                except ClientError as e:
                    assert e.response["Error"]["Code"] in ("404", "NoSuchKey"), e
            else:
                seed, size = real[-1]
                assert get_bytes(s3, VBUCKET, key) == data(seed, size), "latest version %s" % key
    print("OK verify", ",".join(tags))


def list_all(s3, bucket, versions=False):
    keys = []
    if versions:
        tok = {}
        while True:
            r = s3.list_object_versions(Bucket=bucket, **tok)
            keys += [(v["Key"], v["VersionId"], v["IsLatest"], "V", v["Size"], v["ETag"]) for v in r.get("Versions", [])]
            keys += [(v["Key"], v["VersionId"], v["IsLatest"], "D", 0, "") for v in r.get("DeleteMarkers", [])]
            if not r["IsTruncated"]:
                break
            tok = {"KeyMarker": r["NextKeyMarker"], "VersionIdMarker": r["NextVersionIdMarker"]}
    else:
        tok = {}
        while True:
            r = s3.list_objects_v2(Bucket=bucket, **tok)
            keys += [(o["Key"], o["Size"], o["ETag"]) for o in r.get("Contents", [])]
            if not r["IsTruncated"]:
                break
            tok = {"ContinuationToken": r["NextContinuationToken"]}
    return sorted(keys)


def list_check(s3, tags):
    got = list_all(s3, BUCKET)
    want = sorted(k for t in tags for k in plain_keys(t))
    assert [g[0] for g in got] == want, "ListObjectsV2 keys differ:\n got %s\nwant %s" % ([g[0] for g in got], want)
    sizes = {k: s for t in tags for k, s in plain_keys(t).items()}
    for k, s, _ in got:
        assert sizes[k] == s, "list size %s" % k
    # delimiter listing
    r = s3.list_objects_v2(Bucket=BUCKET, Delimiter="/")
    prefixes = sorted(p["Prefix"] for p in r.get("CommonPrefixes", []))
    assert prefixes == sorted("%s/" % t for t in tags), "common prefixes %s" % prefixes
    r = s3.list_objects_v2(Bucket=BUCKET, Prefix=tags[0] + "/", MaxKeys=2)
    assert r["IsTruncated"] and len(r["Contents"]) == 2
    vs = list_all(s3, VBUCKET, versions=True)
    vkeys = sorted(set(v[0] for v in vs))
    wantv = sorted(k for t in tags for k in versioned_expect(t))
    assert vkeys == wantv, "ListObjectVersions keys %s want %s" % (vkeys, wantv)
    print("OK list", ",".join(tags), "plain=%d versions=%d" % (len(got), len(vs)))
    return got, vs


def admin_get(ep, path):
    import json
    import urllib.request
    from botocore.auth import S3SigV4Auth
    from botocore.awsrequest import AWSRequest
    from botocore.credentials import Credentials
    req = AWSRequest(method="GET", url=ep + path)
    S3SigV4Auth(Credentials(AK, SK), "s3", "us-east-1").add_auth(req)
    ctx = None
    if os.environ.get("SMOKE_CA"):
        import ssl
        ctx = ssl.create_default_context(cafile=os.environ["SMOKE_CA"])
    elif os.environ.get("SMOKE_INSECURE") == "1":
        import ssl
        ctx = ssl.create_default_context()
        ctx.check_hostname = False
        ctx.verify_mode = ssl.CERT_NONE
    r = urllib.request.urlopen(urllib.request.Request(ep + path, headers=dict(req.headers.items())), timeout=60, context=ctx)
    return json.loads(r.read())


def admin_info(ep, want_servers, want_drives):
    """GET /minio/admin/v3/info through <ep>: every server of the cluster is listed online with its drives
    (ServerInfo peer RPC over the grid to the other nodes)."""
    info = admin_get(ep, "/minio/admin/v3/info")
    servers = info.get("servers", [])
    online = [s for s in servers if s.get("state") == "online"]
    assert len(online) == want_servers, "servers online %d of %d: %s" % (
        len(online), len(servers), [(s.get("endpoint"), s.get("state")) for s in servers])
    drives = [d for s in servers for d in s.get("drives", [])]
    ok = [d for d in drives if d.get("state") == "ok"]
    assert len(ok) == want_drives, "drives ok %d of %d: %s" % (len(ok), len(drives), [(d.get("endpoint"), d.get("state")) for d in drives])
    print("OK admininfo servers=%d drives=%d versions=%s" % (len(online), len(ok), sorted(set(s.get("version", "?") for s in servers))))


def short_err(e):
    """exception text without addresses, ports and C source line numbers (comparable between runs and binaries)"""
    import re
    t = re.sub(r"\(_ssl\.c:\d+\)", "", str(e))
    t = re.sub(r"\d+\.\d+\.\d+\.\d+", "<ip>", t)
    t = re.sub(r"0x[0-9a-f]+", "<addr>", t)
    return " ".join(t.split())[:160]


def probe_s3(ep):
    try:
        client(ep, read_timeout=20).list_buckets()
        return "ok"
    except ClientError as e:
        return "%s/%s" % (e.response["ResponseMetadata"]["HTTPStatusCode"], e.response["Error"]["Code"])
    except Exception as e:  # noqa
        return "%s: %s" % (type(e).__name__, short_err(e))


def probe_admin(ep):
    import urllib.error
    try:
        info = admin_get(ep, "/minio/admin/v3/info")
    except urllib.error.HTTPError as e:
        return "HTTP %d %s" % (e.code, short_err(e.read()))
    except Exception as e:  # noqa
        return "%s: %s" % (type(e).__name__, short_err(e))
    servers = sorted("%s=%s" % (s.get("endpoint"), s.get("state")) for s in info.get("servers", []))
    drives = [d.get("state") for s in info.get("servers", []) for d in s.get("drives", [])]
    return "%s drives=%d/%d" % (",".join(servers), drives.count("ok"), len(drives))


def main():
    cmd, ep = sys.argv[1], sys.argv[2]
    if cmd == "probe":
        print("s3=%s | admin=%s" % (probe_s3(ep), probe_admin(ep)))
        return
    args = sys.argv[3:]
    s3 = client(ep)
    if cmd == "ready":
        retry(lambda: s3.list_buckets(), tries=int(args[0]) if args else 90, delay=2)
        print("OK ready", ep)
    elif cmd == "write":
        write(s3, args[0])
    elif cmd == "verify":
        verify(s3, args[0].split(","))
    elif cmd == "list":
        list_check(s3, args[0].split(","))
    elif cmd == "snapshot":
        # print a stable digest of both listings (compared across nodes by the shell script)
        tags = args[0].split(",")
        got, vs = list_check(s3, tags)
        print("SNAPSHOT", hashlib.sha256(repr((got, vs)).encode()).hexdigest()[:16])
    elif cmd == "admininfo":
        admin_info(ep, int(args[0]), int(args[1]))
    elif cmd == "mkbucket":
        ensure_bucket(s3, args[0], versioned=len(args) > 1 and args[1] == "versioned")
        print("OK mkbucket", args[0])
    elif cmd == "put":
        bucket, key, size = args[0], args[1], int(args[2])
        retry(lambda: s3.put_object(Bucket=bucket, Key=key, Body=data(key, size)), tries=15, delay=2)
        print("OK put", key, size)
    elif cmd == "get":
        bucket, key, size = args[0], args[1], int(args[2])
        assert get_bytes(s3, bucket, key) == data(key, size), "content mismatch %s" % key
        print("OK get", key, size)
    elif cmd == "putfail":
        bucket, key, size = args[0], args[1], int(args[2])
        try:
            s3.put_object(Bucket=bucket, Key=key, Body=data(key, size))
        except ClientError as e:
            print("OK putfail", e.response["Error"]["Code"])
            return
        raise AssertionError("PUT unexpectedly succeeded")
    else:
        raise SystemExit("unknown command " + cmd)


if __name__ == "__main__":
    try:
        main()
    except AssertionError as e:
        print("FAIL", e)
        sys.exit(1)
    except Exception as e:  # noqa
        print("FAIL", type(e).__name__, e)
        sys.exit(1)
