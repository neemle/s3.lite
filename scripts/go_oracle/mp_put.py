"""Write and read back a deterministic batch of new objects: mp_put.py <endpoint> <prefix> <count>
Used after pool expansion / drive replacement: the server must accept writes (spread over the pools) and serve them back."""
import hashlib
import sys

from common import pattern, pattern_mp
from mp_lib import client, log

ep, prefix, n = sys.argv[1], sys.argv[2], int(sys.argv[3])
c = client(ep)
bad = 0
for i in range(n):
    body = pattern(1000 + i * 13, 500 + i)
    c.put_object(Bucket="plain", Key="%s/obj-%03d" % (prefix, i), Body=body)
    got = c.get_object(Bucket="plain", Key="%s/obj-%03d" % (prefix, i))["Body"].read()
    if hashlib.sha256(got).digest() != hashlib.sha256(body).digest():
        bad += 1
body = pattern_mp(11 * 1024 * 1024, 7)
mp = c.create_multipart_upload(Bucket="plain", Key=prefix + "/mp")
parts = []
for k, off in enumerate((0, 6 * 1024 * 1024), 1):
    r = c.upload_part(Bucket="plain", Key=prefix + "/mp", UploadId=mp["UploadId"], PartNumber=k, Body=body[off:off + 6 * 1024 * 1024])
    parts.append({"PartNumber": k, "ETag": r["ETag"]})
c.complete_multipart_upload(Bucket="plain", Key=prefix + "/mp", UploadId=mp["UploadId"], MultipartUpload={"Parts": parts})
got = c.get_object(Bucket="plain", Key=prefix + "/mp")["Body"].read()
bad += hashlib.sha256(got).digest() != hashlib.sha256(body).digest()
print("put %d objects + 1 multipart under %s, mismatches: %d" % (n, prefix, bad))
sys.exit(1 if bad else 0)
