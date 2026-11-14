"""More partial operations than plain puts: mp_mrfmix.py <endpoint>
New versions, delete markers, version deletes and a bulk delete in the versioned bucket 'ver', a completed multipart upload and a
new bucket, all with a drive of the set missing: each of them leaves an MRF entry (VersionID / Versions / bucket level)."""
import sys

from common import pattern, pattern_mp
from mp_lib import client

c = client(sys.argv[1])
MIB = 1024 * 1024
for k in range(12):
    c.put_object(Bucket="ver", Key="obj%02d" % k, Body=pattern(300 + k, 900 + k))
c.delete_object(Bucket="ver", Key="obj04")
c.delete_object(Bucket="ver", Key="obj05")
vs = c.list_object_versions(Bucket="ver", Prefix="obj06")["Versions"]
c.delete_object(Bucket="ver", Key="obj06", VersionId=vs[-1]["VersionId"])
vs7 = c.list_object_versions(Bucket="ver", Prefix="obj07")["Versions"]
vs8 = c.list_object_versions(Bucket="ver", Prefix="obj08")["Versions"]
c.delete_objects(Bucket="ver", Delete={"Objects": [{"Key": "obj07", "VersionId": vs7[-1]["VersionId"]},
                                                  {"Key": "obj08", "VersionId": vs8[-1]["VersionId"]}]})
mp = c.create_multipart_upload(Bucket="plain", Key="mrf-mp")
parts = []
for i in (1, 2):
    r = c.upload_part(Bucket="plain", Key="mrf-mp", UploadId=mp["UploadId"], PartNumber=i, Body=pattern_mp(6 * MIB, 50 + i))
    parts.append({"PartNumber": i, "ETag": r["ETag"]})
c.complete_multipart_upload(Bucket="plain", Key="mrf-mp", UploadId=mp["UploadId"], MultipartUpload={"Parts": parts})
c.create_bucket(Bucket="mrfb")
c.put_object(Bucket="mrfb", Key="a/b", Body=b"in a bucket made while a drive was away")
print("mix done")
