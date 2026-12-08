"""Sign in as the users of the legacy IAM fixture (zz_oracle_legacysys_test.go, ORACLE_SYS_SET=iam) and record what each may do.
Usage: legacy_iam_check.py <endpoint> <out.json>  (Go reference and Rust port alike; compare with compare_manifests.py)
"""
import json
import sys

from botocore.exceptions import ClientError

from common import *  # noqa

ep, out = sys.argv[1], sys.argv[2]
res = {}


def code(fn, *a, **kw):
    try:
        r = fn(*a, **kw)
        return r["ResponseMetadata"]["HTTPStatusCode"]
    except ClientError as e:
        return e.response.get("Error", {}).get("Code")
    except Exception as e:  # noqa
        return type(e).__name__


for ak, sk in [("legacyplain", "legacysecret1"), ("legacyenc", "legacysecret2"), ("legacygrpuser", "legacysecret3"),
               ("legacyonly", "legacysecret4"), ("legacyplain", "wrong"), ("oracleuser", "oraclesecret123"), ("nosuchuser", "x")]:
    u = client(ep, ak, sk)
    k = ak + ("-badsecret" if sk == "wrong" else "")
    res[k] = {
        "list_buckets": code(u.list_buckets),
        "get_plain": code(u.get_object, Bucket="plain", Key="small-100"),
        "list_plain": code(u.list_objects_v2, Bucket="plain"),
        "put_plain": code(u.put_object, Bucket="plain", Key="iam-legacy-probe", Body=b"x"),
        "get_sse": code(u.get_object, Bucket="sse", Key="sses3-small"),
        "get_ver": code(u.get_object, Bucket="ver", Key="obj1"),
    }
    if res[k]["put_plain"] == 200:
        client(ep).delete_object(Bucket="plain", Key="iam-legacy-probe")
json.dump(res, open(out, "w"), indent=1, sort_keys=True)
log("iam check written", out)
