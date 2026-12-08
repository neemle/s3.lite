"""What a server writes on top of data it did not create (turn `b`: the second server, turn `a`: the first one again)."""
import datetime

from data_initial import mk, multipart, public_read, put
from s3util import MIB, SSEC_KEY2, add_part, complete, noise, ssec, text


def modify(op, c, ctx, t):
    seed = 300 if t == "b" else 400
    # objects the other server wrote: overwrite, delete, retag, copy, metadata rewrite
    put(op, c, "plain", "small-100", noise(100, seed))
    put(op, c, "plain", "new-" + t, noise(300 * 1024, seed + 1))
    op("delete/doomed", c.delete_object, Bucket="plain", Key="doomed-" + t)
    op("retag", c.put_object_tagging, Bucket="plain", Key="retag-" + t, Tagging={"TagSet": [{"Key": "by", "Value": t}]})
    op("copy/mp", c.copy_object, Bucket="plain", Key="copy-mp-" + t, CopySource={"Bucket": "plain", "Key": "mp-done"})
    op("copy/inline", c.copy_object, Bucket="plain", Key="copy-inline-" + t, CopySource={"Bucket": "plain", "Key": "inline-100k"})
    op("copy/self-meta", c.copy_object, Bucket="plain", Key="meta", CopySource={"Bucket": "plain", "Key": "meta"},
       MetadataDirective="REPLACE", Metadata={"rewritten": t}, ContentType="text/x-bed")
    multipart(op, c, "plain", "mp-by-" + t, [5 * MIB, 123], seed=seed + 2)

    # uploads the other server left open
    up = ctx.pending.get("complete-" + t)
    if up:
        add_part(op, c, "pend/complete", up, 3000)
        complete(op, c, "pend/complete", up)
    up = ctx.pending.get("abort-" + t)
    if up:
        op("pend/abort", c.abort_multipart_upload, Bucket=up["bucket"], Key=up["key"], UploadId=up["id"])
        ctx.aborted.append(up)
    up = ctx.pending.get("extend")
    if up:
        add_part(op, c, "pend/extend", up, 5 * MIB)
        if t == "a":
            complete(op, c, "pend/extend", up)
    for name in ("s3-" + t, "ssec-" + t, "comp-" + t):
        up = ctx.pending.get(name)
        if up:
            add_part(op, c, "pend/" + name, up, 4000)
            complete(op, c, "pend/" + name, up)

    # versions and delete markers
    put(op, c, "ver", "obj1", noise(200, seed + 3))
    op("delete/marker", c.delete_object, Bucket="ver", Key="markme-" + t)
    ids = ctx.versions.get("hist-" + t) or [None] * 3
    if ids[1]:
        op("delete/version", c.delete_object, Bucket="ver", Key="hist-" + t, VersionId=ids[1])
    if ids[0]:
        op("tag/old-version", c.put_object_tagging, Bucket="ver", Key="hist-" + t, VersionId=ids[0],
           Tagging={"TagSet": [{"Key": "old", "Value": t}]})
    if ctx.versions.get("undelete-" + t):
        op("delete/delete-marker", c.delete_object, Bucket="ver", Key="undelete-" + t, VersionId=ctx.versions["undelete-" + t])
    put(op, c, "nullver", "k", b"null version rewritten by " + t.encode())

    # object lock
    op("lock/hold-off", c.put_object_legal_hold, Bucket="lock", Key="hold-" + t, LegalHold={"Status": "OFF"})
    op("lock/extend", c.put_object_retention, Bucket="lock", Key="compliance",
       Retention={"Mode": "COMPLIANCE", "RetainUntilDate": datetime.datetime(2032 if t == "b" else 2033, 6, 1)})
    put(op, c, "lock", "new-" + t, b"retained", ObjectLockMode="GOVERNANCE", ObjectLockRetainUntilDate=datetime.datetime(2031, 1, 1))

    # encryption and compression
    put(op, c, "enc", "ssec-new-" + t, noise(200 * 1024, seed + 4), **ssec())
    op("copy/rotate-key", c.copy_object, Bucket="enc", Key="ssec2-rotated-" + t, CopySource={"Bucket": "enc", "Key": "ssec-large"},
       CopySourceSSECustomerAlgorithm="AES256", CopySourceSSECustomerKey=ssec()["SSECustomerKey"], **ssec(SSEC_KEY2))
    if ctx.kms:
        put(op, c, "enc", "s3-new-" + t, noise(200 * 1024, seed + 5), ServerSideEncryption="AES256")
        put(op, c, "enc", "kms-new-" + t, b"kms again " + t.encode(), ServerSideEncryption="aws:kms")
        op("copy/s3", c.copy_object, Bucket="enc", Key="s3-copy-" + t, CopySource={"Bucket": "enc", "Key": "s3-mp"},
           ServerSideEncryption="AES256")
        put(op, c, "defenc", "by-default", b"new version by " + t.encode())
    put(op, c, "comp", "new-%s.txt" % t, text(10 * MIB, seed + 6))
    op("copy/compressed", c.copy_object, Bucket="comp", Key="copy-%s.bin" % t, CopySource={"Bucket": "comp", "Key": "indexed.log"})

    # bucket settings
    op("tagging/cfg", c.put_bucket_tagging, Bucket="cfg", Tagging={"TagSet": [{"Key": "team", "Value": "bed-" + t}]})
    op("policy/cfg", c.put_bucket_policy, Bucket="cfg", Policy=public_read("cfg", "public/"))
    op("policy/delete", c.delete_bucket_policy, Bucket="unpolicy-" + t)
    op("bucket/delete", c.delete_bucket, Bucket="gone-" + t)
    mk(op, c, "made-by-" + t)
    op("versioning/made", c.put_bucket_versioning, Bucket="made-by-" + t, VersioningConfiguration={"Status": "Enabled"})
    op("lifecycle/made", c.put_bucket_lifecycle_configuration, Bucket="made-by-" + t, LifecycleConfiguration={"Rules": [
        {"ID": "r-" + t, "Status": "Enabled", "Filter": {"Prefix": "x/"}, "Expiration": {"Days": 3650}}]})
    put(op, c, "made-by-" + t, "first", b"object in a bucket created in a later turn")
    put(op, c, "cfg", "events/after-" + t, b"matches the notification rule")
