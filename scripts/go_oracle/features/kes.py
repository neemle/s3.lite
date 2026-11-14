"""KES (SSE-KMS through a KES server) scenario (DOS-83), run inside the s3lite-oracle-py container.
  kes.py gen   <ep>                 bucket kb with default SSE-KMS (feat-key2) and objects (explicit key, SSE-S3, default, multipart)
  kes.py check <ep> <out.json> [--mutate]
"""
import hashlib
import sys

from botocore.exceptions import ClientError

from fx import cl, dump, err, pattern, put_mp, versions

KMS = {"ServerSideEncryption": "aws:kms"}


def gen(c):
    c.create_bucket(Bucket="kesb")
    c.put_bucket_versioning(Bucket="kesb", VersioningConfiguration={"Status": "Enabled"})
    c.put_bucket_encryption(Bucket="kesb", ServerSideEncryptionConfiguration={"Rules": [{"ApplyServerSideEncryptionByDefault": {
        "SSEAlgorithm": "aws:kms", "KMSMasterKeyID": "feat-key2"}}]})
    c.put_object(Bucket="kesb", Key="default", Body=pattern(5000, 1))
    c.put_object(Bucket="kesb", Key="explicit", Body=pattern(100 * 1024, 2), SSEKMSKeyId="feat-key3", **KMS)
    c.put_object(Bucket="kesb", Key="sses3", Body=pattern(3000, 3), ServerSideEncryption="AES256")
    c.put_object(Bucket="kesb", Key="small", Body=b"tiny", SSEKMSKeyId="feat-key2", **KMS)
    put_mp(c, "kesb", "mp", [5 * 1024 * 1024, 1024], SSEKMSKeyId="feat-key3", **KMS)
    c.copy_object(Bucket="kesb", Key="copy", CopySource={"Bucket": "kesb", "Key": "explicit"}, SSEKMSKeyId="feat-key2", **KMS)


def rec(c, k, vid):
    r = {}
    try:
        o = c.get_object(Bucket="kesb", Key=k, VersionId=vid)
        body = o["Body"].read()
        h = o["ResponseMetadata"]["HTTPHeaders"]
        r["sha"] = hashlib.sha256(body).hexdigest()[:12]
        r["len"] = len(body)
        r["head"] = {x: h.get(x) for x in ("etag", "x-amz-server-side-encryption", "x-amz-server-side-encryption-aws-kms-key-id",
                                           "x-amz-server-side-encryption-context", "x-amz-mp-parts-count") if h.get(x) is not None}
        o = c.get_object(Bucket="kesb", Key=k, VersionId=vid, Range="bytes=2-40")
        r["range"] = hashlib.sha256(o["Body"].read()).hexdigest()[:12]
    except ClientError as e:
        r["get"] = err(e)
    return r


def snapshot(c):
    d = {}
    for kind, v in sorted(versions(c, "kesb"), key=lambda kv: (kv[1]["Key"], kv[1].get("Size", -1))):
        d["%s#%s" % (v["Key"], v.get("Size", "dm"))] = rec(c, v["Key"], v["VersionId"]) if kind == "v" else {"kind": kind}
    return d


def check(c, out, mutate):
    res = {"start": snapshot(c)}
    try:
        res["bucket_enc"] = c.get_bucket_encryption(Bucket="kesb")["ServerSideEncryptionConfiguration"]
    except ClientError as e:
        res["bucket_enc"] = err(e)
    if mutate:
        c.put_object(Bucket="kesb", Key="m/default", Body=pattern(7000, 31))
        c.put_object(Bucket="kesb", Key="m/explicit", Body=pattern(50 * 1024, 32), SSEKMSKeyId="feat-key3", **KMS)
        c.put_object(Bucket="kesb", Key="m/sses3", Body=pattern(100, 33), ServerSideEncryption="AES256")
        put_mp(c, "kesb", "m/mp", [5 * 1024 * 1024, 77], SSEKMSKeyId="feat-key2", **KMS)
        c.copy_object(Bucket="kesb", Key="m/copy", CopySource={"Bucket": "kesb", "Key": "sses3"}, SSEKMSKeyId="feat-key3", **KMS)
        c.copy_object(Bucket="kesb", Key="m/copy-plain", CopySource={"Bucket": "kesb", "Key": "explicit"}, ServerSideEncryption="AES256")
        try:
            c.put_object(Bucket="kesb", Key="m/badkey", Body=b"x", SSEKMSKeyId="nonexistent-key", **KMS)
            res["badkey"] = "ok"
        except ClientError as e:
            res["badkey"] = err(e)
    res["end"] = snapshot(c)
    dump(out, res)


if __name__ == "__main__":
    c = cl(sys.argv[2])
    if sys.argv[1] == "gen":
        gen(c)
    else:
        check(c, sys.argv[3], "--mutate" in sys.argv)
