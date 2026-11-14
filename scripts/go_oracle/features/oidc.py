"""OpenID identity scenario (DOS-83), run inside the s3lite-oracle-py container (talks to the mock issuer s3lite-feat-oidc).
  oidc.py setup <ep>                  bucket oidcb with an object
  oidc.py sts   <ep> <out.json>       AssumeRoleWithWebIdentity with several tokens (policy claim variants, bad aud, expired, bad signature)
  oidc.py use   <ep> <creds.json> <out>
"""
import json
import sys
import urllib.parse
import xml.etree.ElementTree as ET

import requests

from fx import cl, dump
from ldap import cl_tok, jwt_claims

NS = "{https://sts.amazonaws.com/doc/2011-06-15/}"
ISSUER = "http://s3lite-feat-oidc:8080"


def issue(**q):
    return requests.get(ISSUER + "/issue", params=q, timeout=10).json()["token"]


def sts_web(ep, token, duration=None):
    q = {"Action": "AssumeRoleWithWebIdentity", "WebIdentityToken": token, "Version": "2011-06-15"}
    if duration:
        q["DurationSeconds"] = str(duration)
    r = requests.post(ep + "/?" + urllib.parse.urlencode(q), timeout=30)
    out = {"status": r.status_code}
    try:
        root = ET.fromstring(r.text)
    except ET.ParseError:
        out["body"] = r.text[:200]
        return out, None
    if root.tag.endswith("ErrorResponse"):
        out["error"] = {c.tag.split("}")[-1]: (c.text or "").strip() for c in root.iter() if c.tag.split("}")[-1] in ("Code", "Message", "Type")}
        return out, None
    res = root.find(NS + "AssumeRoleWithWebIdentityResult")
    cr = res.find(NS + "Credentials")
    creds = {k: cr.find(NS + k).text for k in ("AccessKeyId", "SecretAccessKey", "SessionToken", "Expiration")}
    out["tags"] = sorted(c.tag.split("}")[-1] for c in res.iter())
    out["provider"] = res.findtext(NS + "Provider")
    out["audience"] = res.findtext(NS + "Audience")
    out["subject"] = res.findtext(NS + "SubjectFromWebIdentityToken")
    out["claims"] = jwt_claims(creds["SessionToken"])
    return out, creds


CASES = {
    "rw": dict(sub="alice", policy="readwrite"),
    "ro": dict(sub="bob", policy="readonly"),
    "multi": dict(sub="carol", policy="readonly,writeonly"),
    "nopolicy": dict(sub="dave"),
    "unknown_policy": dict(sub="erin", policy="nosuchpolicy"),
    "badaud": dict(sub="frank", policy="readwrite", aud="other"),
    "expired": dict(sub="gina", policy="readwrite", ttl="-100"),
}


def sts_run(ep, out):
    res, creds_out = {}, {}
    for name, q in CASES.items():
        o, c = sts_web(ep, issue(**q))
        res[name] = o
        if c:
            creds_out[name] = c
    t = issue(sub="mallory", policy="readwrite")
    h, p, s = t.split(".")
    o, _ = sts_web(ep, h + "." + p + "." + s[:-4] + "AAAA")
    res["badsig"] = o
    o, _ = sts_web(ep, "not-a-jwt")
    res["garbage"] = o
    o, _ = sts_web(ep, issue(sub="alice", policy="readwrite"), duration=100)
    res["duration100"] = o
    dump(out, res)
    json.dump(creds_out, open(out.replace(".json", ".creds.json"), "w"))


def use(ep, credsf, out):
    creds = json.load(open(credsf))
    res = {}
    for u, cr in sorted(creds.items()):
        c = cl_tok(ep, cr)
        r = {}
        for name, fn in (("list_buckets", lambda c=c: [b["Name"] for b in c.list_buckets()["Buckets"]]),
                         ("get", lambda c=c: len(c.get_object(Bucket="oidcb", Key="o1")["Body"].read())),
                         ("put", lambda c=c, u=u: c.put_object(Bucket="oidcb", Key="by-" + u, Body=b"x")["ResponseMetadata"]["HTTPStatusCode"])):
            try:
                r[name] = fn()
            except Exception as e:  # noqa: BLE001
                r[name] = "ERR %s" % (e.response["Error"]["Code"] if hasattr(e, "response") else repr(e)[:60])
        res[u] = r
    dump(out, res)


if __name__ == "__main__":
    m = sys.argv[1]
    if m == "sts":
        sts_run(sys.argv[2], sys.argv[3])
    elif m == "use":
        use(sys.argv[2], sys.argv[3], sys.argv[4])
    elif m == "setup":
        c = cl(sys.argv[2])
        c.create_bucket(Bucket="oidcb")
        c.put_object(Bucket="oidcb", Key="o1", Body=b"hello oidc")
