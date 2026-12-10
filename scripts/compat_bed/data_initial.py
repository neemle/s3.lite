"""What the first server writes. Later turns (data_modify.py) continue from these names."""
import datetime
import json

from s3util import MIB, SSEC_KEY, add_part, complete, crc32c_b64, crc64nvme_b64, noise, ssec, start_upload, text

TURNS = ("b", "a")  # b: the second server continues, a: the first server continues after the hand-back


def public_read(bucket, prefix):
    return json.dumps({"Version": "2012-10-17", "Statement": [{"Effect": "Allow", "Principal": {"AWS": ["*"]},
                                                              "Action": ["s3:GetObject"], "Resource": ["arn:aws:s3:::%s/%s*" % (bucket, prefix)]}]})


def versioned(op, c, bucket, status="Enabled"):
    op("versioning/%s/%s" % (bucket, status), c.put_bucket_versioning, Bucket=bucket, VersioningConfiguration={"Status": status})


def mk(op, c, bucket, **kw):
    op("bucket/" + bucket, c.create_bucket, Bucket=bucket, **kw)


def put(op, c, bucket, key, body, **kw):
    return op("put/%s/%s" % (bucket, key), c.put_object, Bucket=bucket, Key=key, Body=body, **kw)


def multipart(op, c, bucket, key, sizes, make=noise, seed=50, extra=None, partx=None, crc=False):
    up = start_upload(op, c, "mp/%s/%s" % (bucket, key), bucket, key, parts=0, make=make, seed=seed, extra=extra, partx=partx)
    if up:
        up["crc"] = crc
        for size in sizes:
            add_part(op, c, "mp/%s/%s" % (bucket, key), up, size)
        complete(op, c, "mp/%s/%s" % (bucket, key), up)


def plain(op, c, ctx):
    mk(op, c, "plain")
    for key, n, seed in [("zero", 0, 1), ("small-100", 100, 2), ("inline-100k", 100 * 1024, 3), ("large-300k.bin", 300 * 1024, 4),
                         ("block-1m-plus1", MIB + 1, 5), ("large-3m", 3 * MIB + 17, 6)]:
        put(op, c, "plain", key, noise(n, seed))
    put(op, c, "plain", "folder/", b"")
    put(op, c, "plain", "folder/nested/file.bin", noise(5000, 7))
    put(op, c, "plain", "uni/ünï/コード/файл", b"unicode key")
    put(op, c, "plain", "sp ace+plus%25pct&amp=eq", b"special key")
    put(op, c, "plain", "meta", b"metadata", Metadata={"color": "blue", "n": "1"}, ContentType="application/x-bed",
        CacheControl="max-age=60", ContentDisposition='attachment; filename="x"', ContentLanguage="en",
        Expires=datetime.datetime(2031, 1, 2, 3, 4, 5))
    put(op, c, "plain", "tagged", b"tagged", Tagging="k1=v1&k2=v%202")
    put(op, c, "plain", "rrs", noise(200 * 1024, 8), StorageClass="REDUCED_REDUNDANCY")
    for algo in ("CRC32", "SHA1", "SHA256"):
        put(op, c, "plain", "sum-" + algo.lower(), noise(2000, 9), ChecksumAlgorithm=algo)
    put(op, c, "plain", "sum-crc32c", noise(2000, 9), ChecksumCRC32C=crc32c_b64(noise(2000, 9)))
    put(op, c, "plain", "sum-crc64nvme", noise(2000, 9), ChecksumCRC64NVME=crc64nvme_b64(noise(2000, 9)))
    multipart(op, c, "plain", "mp-done", [5 * MIB, 5 * MIB, 1000], extra={"Metadata": {"kind": "mp"}, "ContentType": "application/x-mp"})
    multipart(op, c, "plain", "mp-sum", [5 * MIB, 100], extra={"ChecksumAlgorithm": "CRC32C"}, crc=True)
    for t in TURNS:
        put(op, c, "plain", "doomed-" + t, b"to be deleted")
        put(op, c, "plain", "retag-" + t, noise(200 * 1024, 10), Tagging="a=1")
        ctx.pending["complete-" + t] = start_upload(op, c, "pend/complete-" + t, "plain", "pend-complete-" + t, seed=60)
        ctx.pending["abort-" + t] = start_upload(op, c, "pend/abort-" + t, "plain", "pend-abort-" + t, seed=70)
    ctx.pending["extend"] = start_upload(op, c, "pend/extend", "plain", "pend-extend", seed=80)
    ctx.pending["left"] = start_upload(op, c, "pend/left", "plain", "pend-left", parts=2, seed=90)


def versions(op, c, ctx):
    mk(op, c, "ver")
    versioned(op, c, "ver")
    for i in range(3):
        put(op, c, "ver", "obj1", noise(100 + i, 100 + i), Metadata={"gen": str(i)})
    put(op, c, "ver", "big", noise(300 * 1024, 110))
    put(op, c, "ver", "big", noise(400 * 1024, 111))
    op("delete/ver/big", c.delete_object, Bucket="ver", Key="big")
    multipart(op, c, "ver", "mpver", [5 * MIB, 4321], seed=120)
    put(op, c, "ver", "mpver", b"second version of the multipart key")
    for t in TURNS:
        ids = [put(op, c, "ver", "hist-" + t, noise(60 + i, 130 + i)) for i in range(3)]
        ctx.versions["hist-" + t] = [r and r.get("VersionId") for r in ids]
        put(op, c, "ver", "undelete-" + t, b"hidden by a marker")
        r = op("delete/ver/undelete-" + t, c.delete_object, Bucket="ver", Key="undelete-" + t)
        ctx.versions["undelete-" + t] = r and r.get("VersionId")
        put(op, c, "ver", "markme-" + t, b"gets a marker later")

    mk(op, c, "nullver")
    put(op, c, "nullver", "k", b"before versioning (null version)")
    versioned(op, c, "nullver")
    put(op, c, "nullver", "k", b"after enabling")
    versioned(op, c, "nullver", "Suspended")
    put(op, c, "nullver", "k", b"suspended: null overwrite")
    put(op, c, "nullver", "k2", noise(200 * 1024, 140))


def locking(op, c, ctx):
    mk(op, c, "lock", ObjectLockEnabledForBucket=True)
    op("lock/config", c.put_object_lock_configuration, Bucket="lock", ObjectLockConfiguration={
        "ObjectLockEnabled": "Enabled", "Rule": {"DefaultRetention": {"Mode": "GOVERNANCE", "Days": 1}}})
    put(op, c, "lock", "default", b"default retention")
    put(op, c, "lock", "compliance", b"compliance", ObjectLockMode="COMPLIANCE", ObjectLockRetainUntilDate=datetime.datetime(2031, 6, 1))
    for t in TURNS:
        put(op, c, "lock", "hold-" + t, noise(200 * 1024, 150), ObjectLockLegalHoldStatus="ON")


def encrypted(op, c, ctx):
    mk(op, c, "enc")
    put(op, c, "enc", "ssec-small", b"customer key payload", **ssec())
    put(op, c, "enc", "ssec-large", noise(300 * 1024, 160), **ssec())
    multipart(op, c, "enc", "ssec-mp", [5 * MIB, 5 * MIB, 777], seed=170, extra=ssec(), partx=ssec())
    if not ctx.kms:
        return
    put(op, c, "enc", "s3-small", b"managed key payload", ServerSideEncryption="AES256")
    put(op, c, "enc", "s3-large", noise(300 * 1024, 180), ServerSideEncryption="AES256")
    multipart(op, c, "enc", "s3-mp", [5 * MIB, 5 * MIB, 777], seed=190, extra={"ServerSideEncryption": "AES256"})
    put(op, c, "enc", "kms-small", b"kms payload", ServerSideEncryption="aws:kms", SSEKMSKeyId="bed-key",
        SSEKMSEncryptionContext="eyJwcm9qZWN0IjoiYmVkIn0=")
    put(op, c, "enc", "kms-large", noise(300 * 1024, 200), ServerSideEncryption="aws:kms")
    mk(op, c, "defenc")
    versioned(op, c, "defenc")
    op("encryption/defenc", c.put_bucket_encryption, Bucket="defenc", ServerSideEncryptionConfiguration={
        "Rules": [{"ApplyServerSideEncryptionByDefault": {"SSEAlgorithm": "AES256"}}]})
    put(op, c, "defenc", "by-default", b"encrypted by the bucket default")
    for t in TURNS:
        ctx.pending["s3-" + t] = start_upload(op, c, "pend/s3-" + t, "enc", "pend-s3-" + t, seed=210,
                                              extra={"ServerSideEncryption": "AES256"})
        ctx.pending["ssec-" + t] = start_upload(op, c, "pend/ssec-" + t, "enc", "pend-ssec-" + t, seed=220, extra=ssec(), partx=ssec())


def compressed(op, c, ctx):
    mk(op, c, "comp")
    put(op, c, "comp", "tiny.txt", text(100, 1))
    put(op, c, "comp", "mid.txt", text(200 * 1024, 2), ContentType="text/plain")
    put(op, c, "comp", "indexed.log", text(20 * MIB, 3))  # above 8 MiB the stream carries a seek index
    put(op, c, "comp", "bymime", text(100 * 1024, 4), ContentType="text/csv")
    multipart(op, c, "comp", "mp.txt", [9 * MIB, 5 * MIB, 4000], make=text, seed=230)
    put(op, c, "comp", "ssec.txt", text(300 * 1024, 5), **ssec(SSEC_KEY))
    if ctx.kms:
        put(op, c, "comp", "s3.txt", text(300 * 1024, 6), ServerSideEncryption="AES256")
        multipart(op, c, "comp", "mp-s3.txt", [9 * MIB, 5 * MIB], make=text, seed=240, extra={"ServerSideEncryption": "AES256"})
    for t in TURNS:
        ctx.pending["comp-" + t] = start_upload(op, c, "pend/comp-" + t, "comp", "pend-%s.txt" % t, size=9 * MIB, make=text, seed=250)


def settings(op, c, ctx):
    mk(op, c, "cfg")
    versioned(op, c, "cfg")
    op("policy/cfg", c.put_bucket_policy, Bucket="cfg", Policy=public_read("cfg", "public/"))
    op("tagging/cfg", c.put_bucket_tagging, Bucket="cfg", Tagging={"TagSet": [{"Key": "team", "Value": "bed"}]})
    op("lifecycle/cfg", c.put_bucket_lifecycle_configuration, Bucket="cfg", LifecycleConfiguration={"Rules": [
        {"ID": "expire", "Status": "Enabled", "Filter": {"Prefix": "logs/"}, "Expiration": {"Days": 3650},
         "NoncurrentVersionExpiration": {"NoncurrentDays": 3000}},
        {"ID": "marker", "Status": "Enabled", "Filter": {"Prefix": "d/"}, "Expiration": {"ExpiredObjectDeleteMarker": True}},
        {"ID": "off", "Status": "Disabled", "Filter": {"Tag": {"Key": "k", "Value": "v"}}, "Expiration": {"Days": 10}}]})
    op("notification/cfg", c.put_bucket_notification_configuration, Bucket="cfg", NotificationConfiguration={
        "QueueConfigurations": [{"Id": "n1", "QueueArn": ctx.webhook_arn, "Events": ["s3:ObjectCreated:*"],
                                 "Filter": {"Key": {"FilterRules": [{"Name": "prefix", "Value": "events/"}]}}}]})
    op("cors/cfg", c.put_bucket_cors, Bucket="cfg", CORSConfiguration={"CORSRules": [{"AllowedMethods": ["GET"], "AllowedOrigins": ["*"]}]})
    put(op, c, "cfg", "public/hello", b"anonymous may read this")
    put(op, c, "cfg", "private", b"anonymous may not")
    mk(op, c, "empty")
    for t in TURNS:
        mk(op, c, "gone-" + t)
        mk(op, c, "unpolicy-" + t)
        op("policy/unpolicy-" + t, c.put_bucket_policy, Bucket="unpolicy-" + t, Policy=public_read("unpolicy-" + t, ""))


def write_initial(op, c, ctx):
    for part in (plain, versions, locking, encrypted, compressed, settings):
        part(op, c, ctx)
