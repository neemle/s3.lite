"""Lifecycle scanner end-to-end check (DOS-83 blocker 1), run inside the s3lite-oracle-py container.
  lifecycle_e2e.py setup <endpoint>             buckets, objects, lifecycle rules (nothing expires before the scanner runs)
  lifecycle_e2e.py wait  <endpoint> <cycles>    wait until the scanner finished that many scan cycles (counted by bucket scans)
  lifecycle_e2e.py dump  <endpoint> <out.json>  every version and delete marker of every bucket
"""
import json
import sys
import time

import requests
from common import client

ENDPOINT = sys.argv[2]


def rule(rid, status="Enabled", prefix=None, tag=None, **actions):
    f = {}
    if tag:
        f = {"Tag": {"Key": tag[0], "Value": tag[1]}}
    elif prefix is not None:
        f = {"Prefix": prefix}
    r = {"ID": rid, "Status": status, "Filter": f}
    r.update(actions)
    return r


import datetime  # noqa: E402

# a past midnight-GMT date: due at once, for the keys the filter selects
EXP_DATE = {"Expiration": {"Date": datetime.datetime(2001, 1, 1)}}
# bucket -> (versioned, rules); every bucket gets the same keys
BUCKETS = {
    # nothing may happen: Days far away, noncurrent days not reached (the shape that was emptied)
    "lc-days": (True, [rule("a", prefix="logs/", Expiration={"Days": 365}, NoncurrentVersionExpiration={"NoncurrentDays": 30})]),
    "lc-dm": (True, [rule("b", prefix="d/", Expiration={"ExpiredObjectDeleteMarker": True})]),
    "lc-disabled": (True, [rule("c", status="Disabled", tag=("k", "v"), **EXP_DATE)]),
    "lc-noncurrent": (True, [rule("e", prefix="logs/", NoncurrentVersionExpiration={"NoncurrentDays": 30})]),
    "lc-future": (True, [rule("f", prefix="", Expiration={"Date": datetime.datetime(2999, 1, 1)})]),
    "lc-newer": (True, [rule("g", prefix="", NoncurrentVersionExpiration={"NoncurrentDays": 30, "NewerNoncurrentVersions": 1})]),
    # something must happen, and only to what the rule selects
    "lc-date-prefix": (True, [rule("h", prefix="logs/", **EXP_DATE)]),
    "lc-date-tag": (True, [rule("i", tag=("k", "v"), **EXP_DATE)]),
    "lc-date-unversioned": (False, [rule("j", prefix="logs/", **EXP_DATE)]),
    "lc-date-disabled-and-enabled": (True, [rule("k", status="Disabled", prefix="", **EXP_DATE), rule("l", prefix="d/", **EXP_DATE)]),
}
KEYS = ["logs/a", "other", "d/x"]


def setup(c):
    for b, (versioned, rules) in BUCKETS.items():
        c.create_bucket(Bucket=b)
        if versioned:
            c.put_bucket_versioning(Bucket=b, VersioningConfiguration={"Status": "Enabled"})
        for k in KEYS:
            c.put_object(Bucket=b, Key=k, Body=b"first " + k.encode())
            extra = {"Tagging": "k=v"} if k == "d/x" else {}
            c.put_object(Bucket=b, Key=k, Body=b"second " + k.encode(), **extra)
        c.put_bucket_lifecycle_configuration(Bucket=b, LifecycleConfiguration={"Rules": rules})
    print("setup done:", len(BUCKETS), "buckets")


def dump(c):
    out = {}
    for b in sorted(BUCKETS):
        r = c.list_object_versions(Bucket=b)
        out[b] = {
            "versions": sorted([v["Key"], v["IsLatest"], v["Size"]] for v in r.get("Versions", [])),
            "deleteMarkers": sorted([v["Key"], v["IsLatest"]] for v in r.get("DeleteMarkers", [])),
        }
        # x-amz-expiration of the latest versions (the lifecycle prediction headers run the same evaluation)
        exp = {}
        for k in KEYS:
            try:
                exp[k] = c.head_object(Bucket=b, Key=k)["ResponseMetadata"]["HTTPHeaders"].get("x-amz-expiration", "")
            except Exception as e:  # noqa: BLE001
                exp[k] = "ERR %s" % type(e).__name__
        out[b]["expiration"] = exp
    return out


def cycles():
    # our server and the reference server publish the same report under their own paths
    for path in ("/s3lite/v2/metrics/cluster", "/minio/v2/metrics/cluster"):
        r = requests.get(ENDPOINT + path, verify=False, timeout=10)
        if r.status_code == 200:
            break
    n = 0.0
    for line in r.text.splitlines():
        if line.startswith("srv_") and "bucket_scans_finished" in line and not line.startswith("#"):
            n = max(n, float(line.split()[-1]))
    return n


mode = sys.argv[1]
c = client(ENDPOINT)
if mode == "setup":
    setup(c)
elif mode == "wait":
    # one cycle scans every bucket once (plus the system volume): N cycles = N * (buckets + 1) finished bucket scans
    want, t0 = int(sys.argv[3]) * (len(BUCKETS) + 1), time.time()
    base = None
    while time.time() - t0 < 1800:
        try:
            n = cycles()
        except Exception as e:  # noqa: BLE001
            n = None
            print("metrics:", e)
        if n is not None:
            base = n if base is None else base
            if n - base >= want:
                print("scanner finished %d bucket scans (counter %s -> %s)" % (n - base, base, n))
                break
        time.sleep(2)
    else:
        sys.exit("scanner did not finish %d cycles" % want)
elif mode == "dump":
    json.dump(dump(c), open(sys.argv[3], "w"), indent=1, sort_keys=True)
    print("dumped", sys.argv[3])
