"""LDAP identity scenario (DOS-83), run inside the s3lite-oracle-py container.
  ldap.py sts   <ep> <out.json>        AssumeRoleWithLDAPIdentity for alice/bob/carol/dave and wrong passwords; STS creds saved to out.json
  ldap.py use   <ep> <sts.json> <out>  what the credentials from sts.json (this run or an earlier server) may do
  ldap.py setup <ep>                   bucket ldapb with an object (root)
"""
import json
import re
import sys
import urllib.parse
import xml.etree.ElementTree as ET

import requests

from fx import cl, dump, err

NS = "{https://sts.amazonaws.com/doc/2011-06-15/}"
USERS = [("alice", "alicepw"), ("bob", "bobpw"), ("carol", "carolpw"), ("dave", "davepw"), ("alice", "wrong"), ("", "x"), ("alice", "")]


def sts_ldap(ep, user, pw, duration=None):
    q = {"Action": "AssumeRoleWithLDAPIdentity", "LDAPUsername": user, "LDAPPassword": pw, "Version": "2011-06-15"}
    if duration:
        q["DurationSeconds"] = str(duration)
    r = requests.post(ep + "/?" + urllib.parse.urlencode(q), timeout=30)
    out = {"status": r.status_code, "ct": r.headers.get("Content-Type")}
    try:
        root = ET.fromstring(r.text)
    except ET.ParseError:
        out["body"] = r.text[:200]
        return out, None
    if root.tag.endswith("ErrorResponse"):
        out["error"] = {c.tag.split("}")[-1]: (c.text or "").strip() for c in root.iter() if c.tag.split("}")[-1] in ("Code", "Message", "Type")}
        return out, None
    res = root.find(NS + "AssumeRoleWithLDAPIdentityResult")
    cr = res.find(NS + "Credentials")
    creds = {k: cr.find(NS + k).text for k in ("AccessKeyId", "SecretAccessKey", "SessionToken", "Expiration")}
    out["tags"] = sorted(c.tag.split("}")[-1] for c in res.iter())
    out["ak_len"] = len(creds["AccessKeyId"])
    out["sk_len"] = len(creds["SecretAccessKey"])
    out["token_is_jwt"] = creds["SessionToken"].count(".") == 2
    out["subject"] = (res.findtext(NS + "SubjectFromWebIdentityToken") or "")
    return out, creds


def jwt_claims(tok):
    import base64
    p = tok.split(".")[1]
    p += "=" * (-len(p) % 4)
    c = json.loads(base64.urlsafe_b64decode(p))
    for k in ("exp", "iat", "accessKey"):
        c.pop(k, None)
    return c


def sts_run(ep, out):
    res, creds_out = {}, {}
    for u, pw in USERS:
        o, creds = sts_ldap(ep, u, pw)
        key = "%s/%s" % (u, "ok" if pw.endswith("pw") else pw or "empty")
        if creds:
            o["claims"] = jwt_claims(creds["SessionToken"])
            creds_out[u] = creds
        res[key] = o
    o, _ = sts_ldap(ep, "alice", "alicepw", duration=100)
    res["alice/duration100"] = o
    o, c2 = sts_ldap(ep, "alice", "alicepw", duration=7200)
    res["alice/duration7200"] = o
    dump(out, res)
    json.dump(creds_out, open(out.replace(".json", ".creds.json"), "w"))


def use(ep, credsf, out):
    creds = json.load(open(credsf))
    res = {}
    for u, cr in sorted(creds.items()):
        c = cl_tok(ep, cr)
        r = {}
        for name, fn in (("list_buckets", lambda c=c: [b["Name"] for b in c.list_buckets()["Buckets"]]),
                         ("get", lambda c=c: len(c.get_object(Bucket="ldapb", Key="o1")["Body"].read())),
                         ("put", lambda c=c, u=u: c.put_object(Bucket="ldapb", Key="by-" + u, Body=b"x")["ResponseMetadata"]["HTTPStatusCode"]),
                         ("delete", lambda c=c, u=u: c.delete_object(Bucket="ldapb", Key="by-" + u)["ResponseMetadata"]["HTTPStatusCode"]),
                         ("other_bucket_get", lambda c=c: c.get_object(Bucket="ldapother", Key="o")["Body"].read()[:3].decode())):
            try:
                r[name] = fn()
            except Exception as e:  # noqa: BLE001
                r[name] = err(e) if hasattr(e, "response") else repr(e)[:80]
        res[u] = r
    dump(out, res)


def cl_tok(ep, cr):
    import boto3
    from botocore.config import Config
    return boto3.client("s3", endpoint_url=ep, aws_access_key_id=cr["AccessKeyId"], aws_secret_access_key=cr["SecretAccessKey"],
                        aws_session_token=cr["SessionToken"], region_name="us-east-1",
                        config=Config(signature_version="s3v4", retries={"max_attempts": 1}, s3={"addressing_style": "path"}))


def setup(ep):
    c = cl(ep)
    for b in ("ldapb", "ldapother"):
        c.create_bucket(Bucket=b)
    c.put_object(Bucket="ldapb", Key="o1", Body=b"hello ldap")
    c.put_object(Bucket="ldapother", Key="o", Body=b"other")


if __name__ == "__main__":
    m = sys.argv[1]
    if m == "sts":
        sts_run(sys.argv[2], sys.argv[3])
    elif m == "use":
        use(sys.argv[2], sys.argv[3], sys.argv[4])
    elif m == "setup":
        setup(sys.argv[2])
