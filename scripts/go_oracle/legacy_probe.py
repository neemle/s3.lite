"""Scratch probe for single legacy-object operations (oracle_run.sh legacy-ops with OPS_SCRIPT=legacy_probe.py OPS_ONLY=1)."""
import json
import sys

from botocore.exceptions import ClientError

from common import *  # noqa

ep, out = sys.argv[1], sys.argv[2]
c = client(ep)
res = {}


def step(name, fn, **kw):
    try:
        r = fn(**kw)
        res[name] = {"status": r["ResponseMetadata"]["HTTPStatusCode"], "tags": sorted((t["Key"], t["Value"]) for t in r.get("TagSet", []))}
    except ClientError as e:
        res[name] = {"error": e.response.get("Error", {}).get("Code"), "status": e.response["ResponseMetadata"]["HTTPStatusCode"]}


step("tags-before", c.get_object_tagging, Bucket="plain", Key="storage-class")
step("put-tags-unversioned", c.put_object_tagging, Bucket="plain", Key="storage-class", Tagging={"TagSet": [{"Key": "a", "Value": "1"}]})
c.put_bucket_versioning(Bucket="plain", VersioningConfiguration={"Status": "Enabled"})
step("put-tags-null", c.put_object_tagging, Bucket="plain", Key="storage-class", VersionId="null", Tagging={"TagSet": [{"Key": "n", "Value": "1"}]})
step("get-tags-null", c.get_object_tagging, Bucket="plain", Key="storage-class", VersionId="null")
step("put-tags-null-2", c.put_object_tagging, Bucket="plain", Key="tagged", VersionId="null", Tagging={"TagSet": [{"Key": "n", "Value": "2"}]})
step("get-tags-null-2", c.get_object_tagging, Bucket="plain", Key="tagged", VersionId="null")
json.dump(res, open(out, "w"), indent=1, sort_keys=True)
print(json.dumps(res, sort_keys=True))
