#!/usr/bin/env python3
"""Generates the policy-engine differential cases (DOS-83): one JSON object per line, consumed by the Go driver
(scripts/go_policy/main.go) and by tests/policy_diff.rs.

    gen_cases.py OUT.jsonl STATIC.json [N_POLICIES]

STATIC.json is the output of the driver's {"op":"static"} line; it provides the exact action universes. Everything is
deterministic (fixed seed): regenerating yields the same cases, only the Go side output may change with the Go version.
"""
import fnmatch
import json
import random
import sys

R = random.Random(83)
OUT = sys.argv[1]
ST = json.load(open(sys.argv[2], encoding="utf-8"))
cases = []

CLEAN = False  # when true the generators avoid constructs the validator rejects, to exercise evaluation of valid policies


def add(case):
    cases.append(case)


def dumps(o):
    return json.dumps(o, separators=(",", ":"), ensure_ascii=R.random() < 0.9)


def pick(seq):
    return seq[R.randrange(len(seq))]


def chance(p):
    return R.random() < p


# ------------------------------------------------------------------------------------------------ action pools
S3 = [a for a in ST["supportedActions"]]
ADMIN = ST["supportedAdminActions"]
KMS = ST["kmsActions"]
STS = ST["stsActions"]
TABLE = ST["supportedTableActions"]
VEC = ST["supportedVectorsActions"]
OBJ = ST["supportedObjectActions"]
WILD_S3 = ["s3:*", "s3:Get*", "s3:Put*", "s3:?etObject", "*", "s3:GetObject*", "s3:*Object*", "s3:List*", "s3:Delete*",
           "s3:Put*Tagging", "s3:*Bucket*", "s3:GetBucket*", "s3:*Version*", "s3:*Retention", "s3:Replicate*", "s3:???Object"]
JUNK_ACTIONS = ["s3:Foo", "", "S3:GetObject", "s3:getobject", "s3:GetObject ", "admin", "s3:", "foo:bar", "s3:Get Object",
                "s3express:CreateSession", "s3express:*", "kms:Foo", "sts:Foo", "admin:Foo", "s3tables:Foo", "s3vectors:Foo"]
WILD_ADMIN = ["admin:*", "admin:Server*", "admin:Get*", "admin:?etUser", "admin:*Quota", "admin:List*"]
WILD_KMS = ["kms:*", "kms:Create*", "kms:?ist*"]
WILD_STS = ["sts:*", "sts:AssumeRole*"]
WILD_TABLE = ["s3tables:*", "s3tables:Get*", "s3tables:List*", "s3tables:*Table*"]
WILD_VEC = ["s3vectors:*", "s3vectors:Get*"]


def s3_actions():
    n = pick([1, 1, 1, 2, 2, 3, 5])
    out = []
    for _ in range(n):
        r = R.random()
        if r < 0.55:
            out.append(pick(S3))
        elif r < 0.8:
            out.append(pick(WILD_S3))
        elif r < 0.9 or CLEAN:
            out.append(pick(OBJ))
        else:
            out.append(pick(JUNK_ACTIONS))
    return out


def family_actions(kind):
    pool, wild = {"admin": (ADMIN, WILD_ADMIN), "kms": (KMS, WILD_KMS), "sts": (STS, WILD_STS),
                  "table": (TABLE, WILD_TABLE), "vectors": (VEC, WILD_VEC)}[kind]
    n = pick([1, 1, 2, 3])
    return [pick(pool) if chance(0.7) else pick(wild) for _ in range(n)]


# ------------------------------------------------------------------------------------------------ resources
BUCKETS = ["b1", "b2", "my-bucket", "logs", "wh", "data-1", "pre", "a"]
PREFIXES = ["", "pre/", "pre/a/", "home/${aws:username}/", "users/${jwt:preferred_username}/", "x/${ldap:username}/",
            "t/${s3:prefix}/", "${aws:username}/", "p/${aws:userid}/", "g/${aws:groups}/", "d/${aws:Referer}/"]


def s3_resource():
    r = R.random() * (0.86 if CLEAN else 1.0)
    b = pick(BUCKETS)
    if r < 0.12:
        return "*"
    if r < 0.30:
        return "arn:aws:s3:::" + b
    if r < 0.55:
        return "arn:aws:s3:::" + b + "/*"
    if r < 0.75:
        return "arn:aws:s3:::" + b + "/" + pick(PREFIXES) + pick(["*", "", "file", "?", "*.txt", "f*e"])
    if r < 0.82:
        return "arn:aws:s3:::" + pick(["b?", "my-*", "*", "?", "d*-1", "*/*", "b1*", "*b1"]) + pick(["", "/*", "/pre/*"])
    if r < 0.86:
        return "arn:aws:s3:::*"
    if r < 0.90:
        return pick(["arn:aws:s3:::", "*arn:aws:s3:::", "*arn:aws:s3:::b1/*", "arn:aws:s3:::/b1", "arn:aws:s3:::/",
                     "arn:aws:s3tables:::", "arn:minio:kms:::", "*foo", "b1/*", "/b1", "arn:aws:s3:::b1/../x", ""])
    if r < 0.95:
        return pick(["arn:aws:s3tables:::bucket/wh/table/*", "arn:aws:s3tables:::*", "arn:minio:kms:::key-*", "arn:minio:kms:::*",
                     "arn:aws:s3:::b1//x", "arn:aws:s3:::b1/pre/../x", "arn:aws:s3:::b1/./x"])
    return pick(["arn:aws:sqs:::q", "arn:aws:s3:b1", "ARN:AWS:S3:::b1", "arn:aws:s3:::b1 ", " arn:aws:s3:::b1"])


def table_resource():
    b = pick(BUCKETS)
    if CLEAN:
        return pick(["arn:aws:s3tables:::*", "*", "arn:aws:s3tables:::bucket/" + b, "arn:aws:s3tables:::bucket/" + b + "/*",
                     "arn:aws:s3tables:::bucket/" + b + "/table/*", "arn:aws:s3tables:::bucket/" + b + "/table/t1", "arn:aws:s3tables:::bucket/*/table/*"])
    return pick(["arn:aws:s3tables:::*", "*", "arn:aws:s3tables:::bucket/" + b, "arn:aws:s3tables:::bucket/" + b + "/*",
                 "arn:aws:s3tables:::bucket/" + b + "/table/*", "arn:aws:s3tables:::bucket/" + b + "/table/t1",
                 "arn:aws:s3tables:::bucket/" + b + "/view/v1", "arn:aws:s3tables:::bucket/*/table/*", "arn:aws:s3tables:::bucket/" + b + "/namespace/n",
                 "arn:aws:s3:::" + b + "/*", "arn:aws:s3tables:::bucket/" + b + "/table", "arn:aws:s3tables:::bucket/" + b + "/table/t1/x",
                 "arn:minio:kms:::k"])


def kms_resource():
    if CLEAN:
        return pick(["arn:minio:kms:::key-*", "arn:minio:kms:::key1", "arn:minio:kms:::*", "*", "arn:minio:kms:::my?key"])
    return pick(["arn:minio:kms:::key-*", "arn:minio:kms:::key1", "arn:minio:kms:::*", "*", "arn:minio:kms:::k.1", "arn:minio:kms:::a/b",
                 "arn:minio:kms:::", "arn:aws:s3:::b1", "arn:minio:kms:::my?key", "arn:minio:kms:::a\\b"])


# ------------------------------------------------------------------------------------------------ conditions
OPS = ["StringEquals", "StringNotEquals", "StringEqualsIgnoreCase", "StringNotEqualsIgnoreCase", "StringLike", "StringNotLike",
       "BinaryEquals", "IpAddress", "NotIpAddress", "Null", "Bool", "NumericEquals", "NumericNotEquals", "NumericLessThan",
       "NumericLessThanEquals", "NumericGreaterThan", "NumericGreaterThanIfExists", "NumericGreaterThanEquals", "DateEquals",
       "DateNotEquals", "DateLessThan", "DateLessThanEquals", "DateGreaterThan", "DateGreaterThanEquals"]
BAD_OPS = ["StringEqualsIfExists", "StringLikeIfExists", "ArnLike", "ArnEquals", "stringequals", "NumericLessThanIfExists",
           "Foo", "", "DateEqualsIfExists", "BoolIfExists", "NullIfExists", "IpAddressIfExists", "StringEquals:StringEquals"]
QUALS = ["ForAnyValue", "ForAllValues"]
BAD_QUALS = ["ForAnyValue:ForAllValues", "forallvalues", "Foo", "ForAnyValues"]
STR_KEYS = ["aws:username", "aws:userid", "aws:groups", "aws:principaltype", "aws:Referer", "aws:UserAgent", "s3:prefix",
            "s3:delimiter", "s3:x-amz-copy-source", "s3:x-amz-server-side-encryption", "s3:x-amz-metadata-directive",
            "s3:x-amz-storage-class", "s3:x-amz-server-side-encryption-customer-algorithm", "s3:x-amz-server-side-encryption-aws-kms-key-id",
            "s3:versionid", "s3:object-lock-mode", "s3:object-lock-legal-hold", "s3:LocationConstraint", "s3:RequestObjectTagKeys",
            "s3:RequestObjectTag/env", "s3:ExistingObjectTag/env", "jwt:preferred_username", "jwt:groups", "jwt:sub", "jwt:email",
            "ldap:username", "ldap:groups", "ldap:user", "s3:x-amz-content-sha256", "s3:signatureversion", "s3:authType",
            "s3:signatureAge", "sts:DurationSeconds", "svc:DurationSeconds", "s3tables:namespace", "s3tables:tableName",
            "s3tables:viewName", "s3tables:KMSKeyArn", "s3tables:SSEAlgorithm", "s3tables:registerLocation", "s3express:SessionMode"]
NUM_KEYS = ["s3:max-keys", "aws:EpochTime", "s3:object-lock-remaining-retention-days", "s3:signatureAge", "sts:DurationSeconds",
            "svc:DurationSeconds"]
DATE_KEYS = ["aws:CurrentTime", "s3:object-lock-retain-until-date"]
BAD_KEYS = ["aws:foo", "s3:prefix/x", "", "AWS:username", "aws:Username", "s3:Prefix", "x-amz-copy-source", "s3:ExistingObjectTag", "jwt:",
            "s3:x-amz-copy-source/a"]
STR_VALS = ["alice", "bob", "admins", "ALICE", "${aws:username}", "${jwt:preferred_username}", "${ldap:username}", "pre/*", "pre/${aws:username}/*",
            "*", "?lice", "AES256", "aws:kms", "COPY", "REPLACE", "", "b1/key", "home/alice/", "home/*", "alice,bob", "True", "true",
            "${aws:userid}", "${aws:groups}", "${s3:prefix}", "${aws:SourceIp}", "a*c", "a?c", "admins*", "*admins", "jwt-user", "READ", "STANDARD",
            "GOVERNANCE", "ON", "x${aws:username}y", "${aws:username", "$aws:username}", "${}", "${unknown:key}",
            "\u00e9", "\u00c9", "\u01c5", "\u0130", "\u00df", "STRA\u1e9eE", "\u03a3\u0391\u03a3", "\u212a", "x${aws:username}${aws:userid}",
            "${aws:username}${aws:username}", "${jwt:sub}${aws:username}", "$${aws:username}", "${aws:username}}", "{aws:username}", "${aws:Referer}",
            "${jwt:preferred_username}/*", "\U0001F600*"]
IPS = ["10.0.0.0/8", "192.168.1.5", "192.168.1.0/24", "::1", "2001:db8::/32", "0.0.0.0/0", "10.1.2.3/32", "fe80::1", "300.1.1.1", "10.0.0.0/33",
       "abc", "10.0.0.1/8", "1.2.3.4/", "::/0", "127.0.0.1", "", "fe80::1%eth0", "::ffff:1.2.3.4", "::ffff:1.2.3.4/120", "::ffff:1.2.3.4/96", "1.2.3.4/0",
       "255.255.255.255/32", "0::0/0", "10.0.0.0/8 ", " 10.0.0.0/8", "10.0.0.0/08", "1.2.3/24", "::1/129", "01.2.3.4", "1.2.3.04/24", "2001:DB8::/32",
       "2001:0db8:0:0:0:0:0:0/32", "1.2.3.4/+8", "1.2.3.4/8x", "::ffff:0:0/96", "64:ff9b::/96"]
REQ_IPS = ["10.1.2.3", "192.168.1.5", "192.168.1.77", "::1", "2001:db8::1", "8.8.8.8", "127.0.0.1", "bad", "", "10.0.0.0", "::ffff:10.1.2.3", "fe80::1%eth0",
           "::FFFF:1.2.3.4", "1.2.3.4", "01.2.3.4", "2001:DB8::1", " 1.2.3.4", "1.2.3.4 ", "::ffff:1.2.3.4", "255.255.255.255", "0.0.0.0", "::", "64:ff9b::1.2.3.4"]
NUMS = ["0", "1", "5", "10", "-1", "100", "1000", "1700000000", "007", "+5", "1.5", "abc", "", " 5", "99999999999999999999", "0x10", "5 ", "-0", "+0",
        "9223372036854775807", "9223372036854775808", "-9223372036854775808", "-9223372036854775809", "1_000", "\u0665", "5\n", "1e3"]
DATES = ["2020-01-01T00:00:00Z", "2030-06-01T12:30:00Z", "2023-11-14T22:13:20Z", "2023-11-14T22:13:20+02:00", "2023-11-14T22:13:20.5Z",
         "2023-11-14", "not-a-date", "", "2023-11-14 22:13:20", "2023-11-14T22:13:20", "1700000000", "2024-02-29T00:00:00Z", "2023-02-29T00:00:00Z",
         "0001-01-01T00:00:00Z", "2023-11-14T22:13:20-00:00", "2023-11-14t22:13:20z", "2023-11-14T5:13:20Z", "2023-13-14T22:13:20Z",
         "2023-11-14T25:13:20Z", "2023-11-14T22:13:20+24:00", "2023-11-14T22:13:20,5Z", "2023-11-14T22:13:20Zx", "2023-11-14T22:13:60Z"]
BOOLS = ["true", "false", "True", "TRUE", "t", "1", "0", "T", "F", "yes", "", "FALSE", "f"]


def scalar(vals):
    r = R.random()
    v = pick(vals)
    if r < 0.03 and isinstance(v, str):
        return pick([True, False, 5, 0, -3, 2.5])
    return v


def values_of(vals, allow_bad=True):
    r = R.random()
    if r < 0.40:
        return scalar(vals)
    if r < 0.93:
        return [scalar(vals) for _ in range(pick([1, 1, 2, 2, 3, 4]))]
    if not allow_bad:
        return [pick(vals)]
    return pick([[], None, {"a": 1}, [[1]], [None], "", [pick(vals), pick(vals), pick(vals)]])


def bool_vals():
    r = R.random()
    if r < 0.5:
        return pick([True, False])
    if r < 0.9:
        return pick(["true", "false"])
    return pick([BOOLS, [True], ["true", "false"], [], 1, None, "TRUE"])


SAFE_ANY = ["aws:userid", "aws:username", "aws:groups", "aws:principaltype", "ldap:user", "ldap:username", "ldap:groups"]


def key_for_clean(op):
    if op in ("IpAddress", "NotIpAddress"):
        return "aws:SourceIp"
    if op == "Bool":
        return "aws:SecureTransport"
    if op.startswith("Numeric"):
        return pick(["aws:EpochTime", "svc:DurationSeconds"])
    if op.startswith("Date"):
        return "aws:CurrentTime"
    return pick(SAFE_ANY)


def key_for(op):
    if CLEAN:
        return key_for_clean(op)
    r = R.random()
    if r < 0.06:
        return pick(BAD_KEYS)
    if r < 0.14:
        return pick(STR_KEYS + NUM_KEYS + DATE_KEYS + ["aws:SourceIp", "aws:SecureTransport"])
    if op in ("IpAddress", "NotIpAddress"):
        return "aws:SourceIp"
    if op == "Bool":
        return "aws:SecureTransport"
    if op.startswith("Numeric"):
        return pick(NUM_KEYS)
    if op.startswith("Date"):
        return pick(DATE_KEYS)
    if op == "Null":
        return pick(STR_KEYS + ["aws:SourceIp", "aws:SecureTransport", "s3:max-keys"])
    return pick(STR_KEYS)


def vals_for_clean(op, key):
    if op in ("IpAddress", "NotIpAddress"):
        return [pick(IPS[:12]) for _ in range(pick([1, 2]))]
    if op in ("Bool", "Null"):
        return pick(["true", "false", True, False])
    if op.startswith("Numeric"):
        return pick([5, 10, 0, "7", 1700000000, 100])
    if op.startswith("Date"):
        return pick(DATES[:5])
    if op == "BinaryEquals":
        return values_of(["YWxpY2U=", "Ym9i", "Zm9v"], False)
    return values_of(STR_VALS, False)


def vals_for(op, key):
    if CLEAN:
        return vals_for_clean(op, key)
    if op in ("IpAddress", "NotIpAddress"):
        return values_of(IPS)
    if op == "Bool":
        return bool_vals()
    if op == "Null":
        return bool_vals()
    if op.startswith("Numeric"):
        return values_of(NUMS) if chance(0.5) else pick([5, 10, 0, 1, 100, 1700000000, -1, "5", "10", [5], [5, 6], 2.5])
    if op.startswith("Date"):
        return values_of(DATES)
    if op == "BinaryEquals":
        return values_of(["YWxpY2U=", "Ym9i", "AES256", "!!", "", "YWxpY2U", "Zm9v", "YW\nxpY2U=", "YWxpY2U==", "Y"])
    if key == "s3:x-amz-copy-source":
        return values_of(["b1/key", "/b1/key", "b1", "my-bucket/a/b", "BAD_BUCKET/x", "b1/", "", "*", "b1/*", "ab/x", "a/x", "b..c/x", "192.168.1.1/x",
                         "x" * 64 + "/o", "b1/../x", "../x"])
    return values_of(STR_VALS)


def condition_block():
    n = pick([1, 1, 1, 2, 2, 3])
    block = {}
    for _ in range(n):
        op = pick(OPS) if (CLEAN or chance(0.93)) else pick(BAD_OPS)
        if chance(0.22):
            op = pick(QUALS) + ":" + op
        elif not CLEAN and chance(0.015):
            op = pick(BAD_QUALS) + ":" + op
        inner = block.setdefault(op, {})
        for _ in range(pick([1, 1, 1, 2])):
            k = key_for(op.split(":")[-1])
            inner[k] = vals_for(op.split(":")[-1], k)
    if not CLEAN and chance(0.02):
        return pick([{}, {"StringEquals": {}}, [], "x", None, {"StringEquals": []}, {"StringEquals": "x"}])
    return block


# ------------------------------------------------------------------------------------------------ statements
def statement(kind=None):
    kind = kind or R.choices(["s3", "admin", "kms", "sts", "table", "vectors", "mixed"], [66, 8, 5, 4, 8, 3, 0 if CLEAN else 6])[0]
    st = {}
    if chance(0.15):
        st["Sid"] = pick(["s1", "", "x y", "é", "a" * 30])
    st["Effect"] = R.choices(["Allow", "Deny"], [65, 35])[0] if (CLEAN or chance(0.97)) else pick(["allow", "DENY", "", "Foo", None, 1, True, ["Allow"]])
    if kind == "s3":
        acts = s3_actions()
    elif kind == "mixed":
        acts = [pick(S3), pick(ADMIN + KMS + STS + TABLE + VEC)]
        R.shuffle(acts)
    else:
        acts = family_actions(kind)
    akey = "Action"
    if chance(0.07):
        akey = "NotAction"
    st[akey] = acts if (len(acts) > 1 or chance(0.7)) else acts[0]
    if not CLEAN and chance(0.03):
        st["Action" if akey == "NotAction" else "NotAction"] = [pick(S3)]
    if not CLEAN and chance(0.01):
        st.pop(akey)
    res_fn = {"s3": s3_resource, "mixed": s3_resource, "vectors": s3_resource, "table": table_resource, "kms": kms_resource,
              "admin": lambda: pick(["arn:aws:s3:::b1", "arn:aws:s3:::b1/*", "*", "arn:aws:s3:::b?"] + ([] if CLEAN else ["arn:minio:kms:::x", "arn:aws:s3:::/x", "arn:aws:s3:::"])),
              "sts": lambda: pick(["*", "arn:aws:s3:::b1"])}[kind]
    rkey = "Resource"
    if chance(0.08):
        rkey = "NotResource"
    want_res = kind in ("s3", "mixed", "table", "vectors") or chance(0.4)
    if want_res and (CLEAN or not chance(0.015)):
        rs = [res_fn() for _ in range(pick([1, 1, 2, 3]))]
        st[rkey] = rs if (len(rs) > 1 or chance(0.7)) else rs[0]
        if not CLEAN and chance(0.02):
            st["NotResource" if rkey == "Resource" else "Resource"] = [res_fn()]
    if chance(0.35):
        st["Condition"] = condition_block()
    if not CLEAN and chance(0.01):
        st[pick(["Principal", "Foo", "Resources", "principal"])] = "*"
    return st


def policy_doc(nst=None):
    doc = {}
    if chance(0.12):
        doc["ID"] = pick(["pid", "", "p1"])
    v = "2012-10-17" if CLEAN else R.choices(["2012-10-17", "", None, "2008-10-17", "2012-10-18", 5], [80, 5, 5, 6, 3, 1])[0]
    if v is not None:
        doc["Version"] = v
    n = nst or pick([1, 1, 1, 2, 2, 3, 4, 6])
    sts = [statement() for _ in range(n)]
    if chance(0.08) and sts:
        sts.append(json.loads(json.dumps(sts[0])))  # exact duplicate
    if chance(0.04) and sts:
        sts.append(json.loads(json.dumps(sts[0])))
    doc["Statement"] = sts
    if not CLEAN and chance(0.01):
        doc["Statement"] = pick([None, {}, sts[0], [], "x", 5, [None], [5], ["x"], [[]]])
    if not CLEAN and chance(0.02):
        doc[pick(["Foo", "Principal", "statement", "VERSION"])] = pick([1, "x", None, {}])
    return doc


def recase(text):
    """json.dumps output with some keys re-cased (Go matches struct fields case-insensitively)."""
    d = json.loads(text)
    if not isinstance(d, dict):
        return text

    def rec(o):
        if isinstance(o, dict):
            out = {}
            for k, v in o.items():
                nk = k.lower() if chance(0.5) else k.upper() if chance(0.3) else k
                out[nk] = rec(v)
            return out
        if isinstance(o, list):
            return [rec(x) for x in o]
        return o
    return dumps(rec(d))


def render(doc):
    text = json.dumps(doc, indent=pick([None, 1, 2]), ensure_ascii=chance(0.9)) if chance(0.2) else dumps(doc)
    r = R.random()
    if r < 0.03:
        text = recase(text)
    elif r < 0.04:
        text = "  \n" + text + "\n\t "
    elif r < 0.05 and text.endswith("}"):
        text = text[:-1] + ',"Version":"2012-10-17"}'  # duplicate key
    return text


# ------------------------------------------------------------------------------------------------ args
ACCOUNTS = ["alice", "bob", "", "admin", "svc-1", "u@example.com"]
GROUPS = [[], ["admins"], ["devs", "ops"], None, ["admins", "a,b"]]
OBJECTS = ["", "x", "file", "pre/a/b", "pre/a/", "pre/", "/lead", "a/../b", "home/alice/f.txt", "home/bob/f.txt", "f.txt", "t.txt", "file.txt",
           "uuid1", "uuid1/data/x", "table", "users/alice/x", "x/alice/y", "pre//x", "./x", "é/ü", "a b", "a*b", "a?b", "pre/alice/z", "${aws:username}"]
CLAIMS = [None, {}, {"policy": "readonly"}, {"roleArn": "arn:minio:iam:::role/x"}, {"sub": "x", "preferred_username": "jwt-user"}]


def materialize(res):
    """turn a resource pattern into a plausible (bucket, object) request"""
    p = res
    for pre in ("arn:aws:s3:::", "arn:aws:s3tables:::", "arn:minio:kms:::"):
        if p.startswith(pre):
            p = p[len(pre):]
    p = p.lstrip("*") if p.startswith("*") and len(p) > 1 and chance(0.5) else p
    p = "".join(pick("ab1-/") if c == "?" else c for c in p)
    while "*" in p:
        p = p.replace("*", pick(["", "x", "x/y", "a.txt", "pre/q"]), 1)
    if "/" in p:
        b, o = p.split("/", 1)
        return b, o
    return p, ""


def cond_values(keys):
    m = {}
    for k in keys:
        if not chance(0.75):
            continue
        base = k.split("/")[0]
        name = k[len(base.split(":")[0]) + 1:] if ":" in base else k
        if k.startswith("s3:RequestObjectTag/") or k.startswith("s3:ExistingObjectTag/"):
            name = k.split(":", 1)[1]
        if base in ("aws:SourceIp",):
            vals = [pick(REQ_IPS) for _ in range(pick([1, 1, 2]))]
        elif base == "aws:SecureTransport":
            vals = [pick(["true", "false", "TRUE", "1"])]
        elif base in ("aws:CurrentTime", "s3:object-lock-retain-until-date"):
            vals = [pick(DATES)]
        elif base in NUM_KEYS or base == "aws:EpochTime":
            vals = [pick(NUMS)]
        else:
            vals = [pick(STR_VALS[:20] + ["pre/x", "alice", "bob", "${aws:userid}", "alice${aws:userid}", "\u00e9", "\u03a3\u0391\u03a3", "\u0130", "ALICE", "Admins"])
                    for _ in range(pick([1, 1, 2, 3]))]
        if chance(0.01):
            vals = []
        if chance(0.12):
            vals = [""] + vals
        if chance(0.08) and name[:1].islower():
            name = "-".join(x.capitalize() for x in name.split("-"))
        m[name] = vals
    return m


def policy_keys(doc):
    keys = []
    try:
        for st in doc["Statement"]:
            c = st.get("Condition")
            if isinstance(c, dict):
                for inner in c.values():
                    if isinstance(inner, dict):
                        keys.extend(inner.keys())
    except Exception:
        pass
    return keys


def policy_actions(doc):
    out, ress = [], []
    try:
        for st in doc["Statement"]:
            for k in ("Action", "NotAction"):
                a = st.get(k)
                a = [a] if isinstance(a, str) else a if isinstance(a, list) else []
                out.extend(x for x in a if isinstance(x, str))
            for k in ("Resource", "NotResource"):
                a = st.get(k)
                a = [a] if isinstance(a, str) else a if isinstance(a, list) else []
                ress.extend(x for x in a if isinstance(x, str))
    except Exception:
        pass
    return out, ress


def concrete_action(a):
    if "*" not in a and "?" not in a:
        return a
    pool = S3 + ADMIN + KMS + STS + TABLE + VEC
    m = [x for x in pool if fnmatch.fnmatchcase(x, a)]
    return pick(m) if m else a


def make_args(doc, n=8):
    acts, ress = policy_actions(doc)
    keys = policy_keys(doc)
    args = []
    for i in range(n):
        if acts and chance(0.75):
            act = concrete_action(pick(acts))
        else:
            act = pick(S3 + ADMIN[:10] + KMS[:4] + TABLE[:10] + JUNK_ACTIONS[:4])
        if ress and chance(0.7):
            b, o = materialize(pick(ress))
        else:
            b, o = pick(BUCKETS + [""]), pick(OBJECTS)
        if chance(0.25):
            o = pick(OBJECTS)
        if chance(0.1):
            b = ""
        a = {"account": pick(ACCOUNTS), "groups": pick(GROUPS), "action": act, "bucket": b, "object": o,
             "conditions": cond_values(keys + (["aws:username"] if chance(0.3) else []))}
        if chance(0.25):
            a["owner"] = True
        if chance(0.12):
            a["denyOnly"] = True
        if chance(0.1):
            a["claims"] = pick(CLAIMS)
        if chance(0.05):
            a["originalAction"] = act
        if chance(0.5):
            a["conditions"].setdefault("username", [a["account"]])
        args.append(a)
    return args


# ------------------------------------------------------------------------------------------------ mutation (syntax errors)
JUNK = ['{', '}', '[', ']', '"', ',', ':', 'x', 'X', '1', '\\', ' ', '\n', 'tru', 'nul', "'", '/', '-', '.', 'e', 'é', '\x01', '﻿', '0']


def mutate(text):
    r = R.random()
    if not text:
        return "{"
    i = R.randrange(len(text))
    if r < 0.25:
        return text[:i]
    if r < 0.45:
        return text[:i] + text[i + 1:]
    if r < 0.7:
        return text[:i] + pick(JUNK) + text[i:]
    if r < 0.9:
        return text[:i] + pick(JUNK) + text[i + 1:]
    return text + pick(["x", "{}", ",", " 1", "\n\n[", "}", "]"])


SYNTAX_FIXED = ['', ' ', '{', '}', '[', ']', 'null', 'true', 'false', '5', '"x"', '[]', '{}', '{"Statement":}', '{"Statement":[}', "{'a':1}",
                '{"a":1,}', '{"a" 1}', '{"a":1 "b":2}', '{"a":tru}', '{"a":nul}', '{"a":01}', '{"a":1.}', '{"a":-}', '{"a":.5}', '{"a":1e}',
                '{"a":"\\x"}', '{"a":"\\u12"}', '{"a":"\x01"}', '{"Statement":[]}{', '{"Statement":[]} x', '{}{}', '[{}]', '{"a":NaN}',
                '{"a":+1}', '﻿{}', '/* c */{}', '{"a":1}//x', '{"a":[1,]}', '{"a":[,1]}', '{,}', '{"a"}', '{"a":}', '{"a":"b"', '{"a":"b',
                '{"a":"\\', '{"a":1e999}', '{"Statement":[{"Effect":"Allow"}', '{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:*"],"Resource":["arn:aws:s3:::*"]}]}x',
                '{"a":"é"}', '{"é":1}', 'é', '{"a":1}\x00', '{"a":[1 2]}', '{"a":{"b":1 "c":2}}', '{"a":tx}', '{"a":-x}', '{"a":1e+}', '{"a":0x1}', "\t\n{}\r ",
                '[1,2', '{"Statement":[{"Effect":"Allow","Action":"s3:*","Resource":"*"},]}', '{"Statement":[{"Effect":"Allow",}]}']


# ------------------------------------------------------------------------------------------------ main generation
def gen_policy_cases(n):
    global CLEAN
    for i in range(n):
        CLEAN = chance(0.6)
        doc = policy_doc()
        CLEAN = False
        text = render(doc)
        if chance(0.05):
            text = mutate(text)
        case = {"op": "policy", "policy": text, "args": make_args(doc, pick([4, 6, 8]))}
        if chance(0.08):
            case["actionsFor"] = {"bucket": pick(BUCKETS), "object": pick(OBJECTS), "cond": cond_values(policy_keys(doc))}
        if chance(0.05):
            case["actions"] = [pick(["b1/x", "b1/", "b1", "pre/a", "my-bucket/pre/x"])]
        add(case)


def gen_big_policy_cases(n):
    """more than 10 statements: the Go server drops duplicate statements by hashing there instead of comparing"""
    global CLEAN
    for _ in range(n):
        CLEAN = chance(0.7)
        sts = [statement() for _ in range(pick([11, 12, 15, 20]))]
        CLEAN = False
        for _ in range(pick([2, 4, 6])):
            dup = json.loads(json.dumps(pick(sts)))
            r = R.random()
            if r < 0.3:
                dup["Sid"] = "other"
            elif r < 0.5 and isinstance(dup.get("Action"), list):
                dup["Action"] = list(reversed(dup["Action"]))
            elif r < 0.6:
                dup["Effect"] = "Deny" if dup.get("Effect") == "Allow" else "Allow"
            sts.insert(R.randrange(len(sts) + 1), dup)
        doc = {"Version": "2012-10-17", "Statement": sts}
        add({"op": "policy", "policy": render(doc), "args": make_args(doc, 6)})


def gen_merge_cases(n):
    for _ in range(n):
        docs = [policy_doc(pick([1, 2, 3])) for _ in range(pick([1, 2, 2, 3]))]
        if chance(0.3):
            docs.append(json.loads(json.dumps(docs[0])))
        if chance(0.2):
            docs[-1].pop("Version", None)
        merged = {"Statement": [s for d in docs for s in (d["Statement"] if isinstance(d.get("Statement"), list) else [])]}
        add({"op": "merge", "policies": [dumps(d) for d in docs], "args": make_args(merged, 6)})


def principal():
    return R.choices(["*", {"AWS": "*"}, {"AWS": ["*"]}, {"AWS": ["alice", "bob"]}, {"AWS": "arn:aws:iam::123:user/al*"}, {"AWS": []}, {},
                      "alice", {"Foo": "*"}, {"AWS": "*", "Foo": "x"}, None, {"AWS": ["a?ice"]}, {"AWS": 5}, ["*"]],
                     [30, 15, 10, 15, 4, 2, 2, 2, 2, 1, 1, 3, 1, 1])[0]


def bp_statement(bucket):
    st = {"Effect": R.choices(["Allow", "Deny"], [70, 30])[0] if chance(0.97) else pick(["x", ""]),
          "Principal": principal()}
    obj = chance(0.5)
    pool = [pick(OBJ), pick(OBJ), pick(WILD_S3), "s3:GetObject", "s3:PutObject", "s3:ListBucket", "s3:GetBucketLocation", "s3:*"]
    pool_b = ["s3:ListBucket", "s3:GetBucketLocation", "s3:ListBucketMultipartUploads", "s3:DeleteBucket", "s3:PutBucketPolicy", pick(WILD_S3)]
    acts = [pick(pool if obj else pool_b) for _ in range(pick([1, 1, 2, 3]))]
    if chance(0.03):
        acts.append(pick(JUNK_ACTIONS + ADMIN[:3] + TABLE[:2]))
    st["NotAction" if chance(0.05) else "Action"] = acts if len(acts) > 1 or chance(0.5) else acts[0]
    b = bucket if chance(0.85) else pick(BUCKETS)
    ress = [pick(["arn:aws:s3:::" + b, "arn:aws:s3:::" + b + "/*", "arn:aws:s3:::" + b + "/pre/*", "arn:aws:s3:::*", "*",
                  "arn:aws:s3:::" + b[:2] + "*", "arn:aws:s3:::" + b + "?", "arn:aws:s3:::" + b[:-1] + "?/*", s3_resource()]) for _ in range(pick([1, 1, 2]))]
    st["NotResource" if chance(0.06) else "Resource"] = ress if len(ress) > 1 or chance(0.5) else ress[0]
    if chance(0.3):
        st["Condition"] = condition_block()
    if chance(0.1):
        st["Sid"] = "s"
    return st


def gen_bucket_policy_cases(n):
    for _ in range(n):
        bucket = pick(BUCKETS)
        doc = {"Version": pick(["2012-10-17", "2012-10-17", "", "2008-10-17"]), "Statement": [bp_statement(bucket) for _ in range(pick([1, 1, 2, 3]))]}
        if chance(0.1):
            doc["ID"] = "x"
        if chance(0.06):
            doc["Statement"].append(json.loads(json.dumps(doc["Statement"][0])))
        text = render(doc)
        if chance(0.04):
            text = mutate(text)
        acts, ress = policy_actions(doc)
        keys = policy_keys(doc)
        args = []
        for _ in range(pick([4, 6, 8])):
            act = concrete_action(pick(acts)) if acts and chance(0.7) else pick(S3 + ["s3:Foo"])
            b, o = materialize(pick(ress)) if ress and chance(0.7) else (bucket, pick(OBJECTS))
            if chance(0.3):
                b = bucket
            a = {"account": pick(ACCOUNTS + ["*", "arn:aws:iam::123:user/alice"]), "groups": pick(GROUPS), "action": act, "bucket": b, "object": o,
                 "conditions": cond_values(keys)}
            if chance(0.2):
                a["owner"] = True
            args.append(a)
        add({"op": "bucketpolicy", "policy": text, "bucket": bucket, "args": args})


def gen_syntax_cases():
    for s in SYNTAX_FIXED:
        add({"op": "policy", "policy": s, "args": []})
        add({"op": "bucketpolicy", "policy": s, "bucket": "b1", "args": []})


# wildcard ---------------------------------------------------------------------------------------------------
def gen_wildcard_cases():
    pairs = []
    pa, ta = "ab/?*", "ab/"
    for _ in range(5000):
        pairs.append(["".join(pick(pa) for _ in range(R.randrange(0, 7))), "".join(pick(ta) for _ in range(R.randrange(0, 7)))])
    fixed = [["a?", "a"], ["a?b", "a"], ["a*?", "a"], ["*a?", "a"], ["", ""], ["", "a"], ["*", ""], ["?", ""], ["??", "a"], ["a*b*c?", "abc"],
             ["abc*", "ab"], ["abc*c", "abcd"], ["ab*??d", "abxxc"], ["ab*??d", "abxc"], ["ab??d", "abxc"], ["ab??d", "abc"], ["ab??d", "abcxdd"],
             ["é", "é"], ["?", "é"], ["??", "é"], ["a?", "aé"], ["*é", "é"], ["a*", "ab/c"], ["a/*", "a/"], ["a/*", "a"], ["*/", "a/"],
             ["**", "x"], ["a**b", "ab"], ["a*?*b", "ab"], ["?*?", "a"], ["*?*", ""], ["x*y*?", "xy"], ["x*y*?*", "xy"], ["*a*?", "a"],
             ["bucket/*", "bucket/"], ["bucket/*", "bucket"], ["mybucke?", "mybucket"], ["mybucke?", "mybucket/"], ["*", "a/b/c"], ["a?c*", "a"]]
    pairs = fixed + pairs
    for i in range(0, len(pairs), 500):
        add({"op": "wildcard", "pairs": pairs[i:i + 500]})


def gen_resource_cases():
    strs = ["*", "arn:aws:s3:::", "arn:aws:s3:::*", "arn:aws:s3:::b1", "arn:aws:s3:::b1/*", "arn:aws:s3:::/x", "arn:aws:s3tables:::", "arn:aws:s3tables:::*",
            "arn:aws:s3tables:::bucket/wh/table/t", "arn:minio:kms:::", "arn:minio:kms:::key", "arn:minio:kms:::a.b", "arn:minio:kms:::a/b", "*arn:aws:s3:::",
            "*arn:aws:s3:::b", "*/x", "**", "*x", "", "x", "arn:aws:s3", "arn:aws:s3::b", "arn:aws:s3:::b1/${aws:username}/*", "arn:aws:s3:::${aws:username}",
            "arn:aws:s3:::b1/${aws:username", "arn:aws:s3:::b1/$", "arn:aws:s3:::b1/$$", "arn:aws:s3:::b1/${a}", "arn:aws:s3:::b1/${jwt:sub}/x",
            "arn:aws:s3:::b1/${s3:prefix}", "arn:aws:s3:::b1/${aws:username}${aws:username}", "arn:minio:kms:::${aws:username}", "arn:aws:s3:::b1/pre/*",
            "arn:aws:s3:::b?", "arn:aws:s3:::b1/../x", "arn:aws:s3:::b1/./x", "arn:aws:s3:::b1//x", "arn:aws:s3:::b1/x/", "arn:aws:s3:::b1/x/../"]
    matches = ["b1", "b1/", "b1/x", "b1/x/", "b1/alice/x", "b1/pre/a", "x", "", "/", "bucket/", "alice", "b1/../x", "b1/./x", "b1//x", "b1/y/..", "b1/jwt-user/x",
               "${aws:username}", "b1/${aws:username}/x", "key", "a/b"]
    for s in strs:
        for b in ["b1", "b1x", "", "x"]:
            conds = pick([{}, {"username": ["alice"]}, {"username": [""]}, {"username": ["a*"]}, {"username": ["alice"], "preferred_username": ["jwt-user"], "sub": ["u1"]},
                          {"prefix": ["p"]}, {"username": []}, {"userid": ["alice"], "groups": ["g1", "g2"]}])
            add({"op": "resource", "policy": s, "bucket": b, "actions": matches, "cond": conds})


def gen_claims_cases():
    claims = [{"policy": "a,b"}, {"policy": ["a", "b,c", 5, None, " d "]}, {"policy": 5}, {"policy": ""}, {"policy": " , "}, {"policy": []},
              {"policy": [[]]}, {"policy": ["", "x"]}, {"policy": None}, {"policy": {"a": 1}}, {"other": "x"}, {"policy": ["a b", "c"]}]
    for c in claims:
        add({"op": "claims", "claims": c, "name": "policy"})
        add({"op": "claims", "claims": c, "name": "missing"})
    add({"op": "claims", "claims": None, "name": "policy"})


def gen_sprint_cases():
    texts = ["null", "true", "false", "0", "-0", "1", "-1", "5", "10", "100", "1000", "100000", "123456", "1234567", "1000000", "10000000",
             "123456789", "1e6", "1e20", "1e21", "1e22", "1.5", "0.5", "0.1", "0.000001", "0.0000001", "1.0", "2.50", "1e-5", "1e-4", "1.5e300",
             "12345678901234567890", "9007199254740993", "-1.25e-7", "3.14159265358979", "100000000000000000000", "1E3", "0.0", "-0.0",
             '"x"', '""', '"a b"', "[]", "[1,2,3]", '["a","b"]', '[1,"a",true,null]', "[[1,2],[3]]", "{}", '{"a":1}',
             '{"b":2,"a":[1,2],"c":{"z":1,"y":null}}', '{"a":1,"a":2}', "[1.5,1e6,1e21]", '"\\u00e9"', '"\\ud83d\\ude00"', "x", "[1,", '{"a":}']
    add({"op": "sprint", "actions": texts})


def gen_probe_cases():
    names = []
    for a in S3 + ADMIN + KMS + STS + TABLE + VEC + JUNK_ACTIONS + WILD_S3 + WILD_ADMIN + WILD_KMS + WILD_STS + WILD_TABLE + WILD_VEC:
        names.append(a)
        if chance(0.35) and len(a) > 3:
            names.append(a[:-1] + "*")
        if chance(0.3) and len(a) > 3:
            names.append(a[:R.randrange(2, len(a))] + "*")
        if chance(0.2) and len(a) > 3:
            i = R.randrange(1, len(a))
            names.append(a[:i] + "?" + a[i + 1:])
        if chance(0.1):
            names.append(a.lower())
    names += ["", "*", "?", "a*", "adm*", "admin*", "admin:", "s3", "s3:", "s", "k*", "kms", "sts*", "s3t*", "s3tables*", "s3v*", "s3express:CreateSession",
              "admin:*", "ad?in:Heal", "?dmin:Heal", "*:Heal", "*:*", "adm?n:*", "admin:Hea?", "admin:H*l", "admin:*ealth*", "s3?*"]
    for i in range(0, len(names), 40):
        add({"op": "probe", "actions": names[i:i + 40]})


# ------------------------------------------------------------------------------------------------ hand written
def sd(effect, actions, resources=None, cond=None, **kw):
    st = {"Effect": effect, "Action": actions}
    if resources is not None:
        st["Resource"] = resources
    if cond:
        st["Condition"] = cond
    st.update(kw)
    return st


def A(action, bucket="", obj="", account="alice", **kw):
    a = {"account": account, "action": action, "bucket": bucket, "object": obj}
    a.update(kw)
    return a


def pol(*sts, version="2012-10-17"):
    return dumps({"Version": version, "Statement": list(sts)})


def gen_handwritten():
    H = []

    def hp(text, args, **extra):
        c = {"op": "policy", "policy": text, "args": args}
        c.update(extra)
        H.append(c)

    # bucket-level mutation hardening (sensitive actions vs object-only pattern)
    for act in ["s3:DeleteBucket", "s3:PutBucketPolicy", "s3:ListBucket", "s3:CreateBucket", "s3:PutBucketTagging", "s3:ForceDeleteBucket",
                "s3:GetBucketLocation", "s3:PutBucketVersioning", "s3:PutReplicationConfiguration", "s3:PutBucketCors", "s3:PutInventoryConfiguration"]:
        for res in ["arn:aws:s3:::b1/*", "arn:aws:s3:::b1", "arn:aws:s3:::*", "*", "arn:aws:s3:::b?", "arn:aws:s3:::b1?", "arn:aws:s3:::mybucke?"]:
            for eff in ["Allow", "Deny"]:
                hp(pol(sd(eff, ["s3:*"], [res])), [A(act, "b1"), A(act, "mybucket"), A(act, "b1", "o"), A(act, "")])
                hp(pol(sd("Allow", ["s3:*"], ["*"]), sd("Deny", [act], [res])), [A(act, "b1"), A(act, "b1", "o")])
        hp(pol({"Effect": "Allow", "Action": ["s3:*"], "NotResource": ["arn:aws:s3:::b1/*"]}), [A(act, "b1"), A(act, "b2"), A(act, "b1", "o")])
        hp(pol({"Effect": "Allow", "Action": ["s3:*"], "NotResource": ["arn:aws:s3:::b1"]}), [A(act, "b1"), A(act, "b2"), A(act, "b1", "o")])
        hp(pol({"Effect": "Allow", "Action": ["s3:*"], "NotResource": ["arn:aws:s3:::b?"]}), [A(act, "b1"), A(act, "b2")])
    # empty bucket + empty object (KMS two phase) and plain
    hp(pol(sd("Allow", ["kms:*"])), [A("kms:CreateKey"), A("kms:CreateKey", "k1"), A("kms:Status", "", "x")])
    hp(pol(sd("Allow", ["kms:*"], ["arn:minio:kms:::key-*"])), [A("kms:CreateKey"), A("kms:CreateKey", "key-1"), A("kms:CreateKey", "key-1", "x"), A("kms:CreateKey", "other"),
                                                                 A("kms:CreateKey", "", "")])
    hp(pol(sd("Deny", ["kms:*"], ["arn:minio:kms:::key-*"]), sd("Allow", ["kms:*"])), [A("kms:CreateKey", "key-1"), A("kms:CreateKey", "k"), A("kms:CreateKey")])
    hp(pol({"Effect": "Allow", "Action": ["kms:*"], "NotResource": ["arn:minio:kms:::key-*"]}), [A("kms:CreateKey", "key-1"), A("kms:CreateKey", "k"), A("kms:CreateKey")])
    hp(pol(sd("Allow", ["kms:*"], ["*"])), [A("kms:CreateKey", "k1"), A("kms:CreateKey"), A("kms:CreateKey", "", "")])
    # admin
    hp(pol(sd("Allow", ["admin:*"])), [A("admin:Heal"), A("admin:ListUsers", "b1"), A("admin:SetBucketQuota", "b1"), A("admin:CreateUser")])
    hp(pol(sd("Allow", ["admin:*"], ["arn:aws:s3:::b1"])), [A("admin:SetBucketQuota", "b1"), A("admin:SetBucketQuota", "b2"), A("admin:ListUsers", "b2"),
                                                           A("admin:Heal", "b1"), A("admin:Heal", "b3", "o")])
    hp(pol(sd("Allow", ["admin:GetBucketQuota", "admin:ListUsers"], ["arn:aws:s3:::b1/*"])), [A("admin:GetBucketQuota", "b1"), A("admin:GetBucketQuota", "b1", "o"),
                                                                                                A("admin:ListUsers", "zzz"), A("admin:ListUsers")])
    hp(pol(sd("Allow", ["admin:Get*"], ["arn:aws:s3:::b1"])), [A("admin:GetBucketQuota", "b1"), A("admin:GetBucketQuota", "b2"), A("admin:GetUser", "b2")])
    hp(pol(sd("Deny", ["admin:CreateServiceAccount", "admin:ChangeMyPassword"]), sd("Allow", ["admin:*"])), [A("admin:CreateServiceAccount", denyOnly=True),
                                                                                                           A("admin:ChangeMyPassword", denyOnly=True), A("admin:ListUsers")],
       actionsFor={"bucket": "", "object": "", "cond": {}})
    hp(pol(sd("Allow", ["admin:ListUsers"])), [A("admin:CreateServiceAccount", denyOnly=True), A("admin:ChangeMyPassword")],
       actionsFor={"bucket": "b1", "object": "", "cond": {}})
    # resource variants
    for res in ["arn:aws:s3:::b1/${aws:username}/*", "arn:aws:s3:::${aws:username}", "arn:aws:s3:::b1/${jwt:preferred_username}/*", "arn:aws:s3:::*/${aws:username}",
                "arn:aws:s3:::b1/${s3:prefix}", "arn:aws:s3:::b1/$", "arn:aws:s3:::b1/${aws:username", "arn:aws:s3:::b1/$${aws:username}"]:
        hp(pol(sd("Allow", ["s3:GetObject"], [res])), [A("s3:GetObject", "b1", "alice/x", conditions={"username": ["alice"]}), A("s3:GetObject", "alice", "x", conditions={"username": ["alice"]}),
                                                        A("s3:GetObject", "b1", "jwt-user/x", conditions={"preferred_username": ["jwt-user"]}),
                                                        A("s3:GetObject", "b1", "alice/x", conditions={"username": [""]}), A("s3:GetObject", "b1", "${aws:username}/x"),
                                                        A("s3:GetObject", "b1", "a*/x", conditions={"username": ["a*"]}), A("s3:GetObject", "b1", "p", conditions={"prefix": ["p"]}),
                                                        A("s3:GetObject", "b1", "$/x"), A("s3:GetObject", "b1", "$")])
    # path.Clean branch of Resource.Match
    hp(pol(sd("Allow", ["s3:GetObject"], ["arn:aws:s3:::b1/x"])), [A("s3:GetObject", "b1", "x"), A("s3:GetObject", "b1", "./x"), A("s3:GetObject", "b1", "y/../x"),
                                                                    A("s3:GetObject", "b1", "x/"), A("s3:GetObject", "b1", "/x"), A("s3:GetObject", "b1", "x//")])
    hp(pol(sd("Allow", ["s3:GetObject"], ["arn:aws:s3:::b1/a/b"])), [A("s3:GetObject", "b1", "a//b"), A("s3:GetObject", "b1", "a/./b"), A("s3:GetObject", "b1", "a/c/../b")])
    # tables implicit actions
    for tact in ["s3tables:GetTableData", "s3tables:PutTableData", "s3tables:DeleteTable", "s3tables:*", "s3tables:CreateTableBucket", "s3tables:CreateWarehouse",
                 "s3tables:GetTable", "s3tables:ListTableBuckets"]:
        for res in ["arn:aws:s3tables:::bucket/wh/table/uuid1", "arn:aws:s3tables:::bucket/wh/table/*", "arn:aws:s3tables:::bucket/wh/*", "arn:aws:s3tables:::*", "*",
                    "arn:aws:s3tables:::bucket/wh", "arn:aws:s3tables:::bucket/*", "arn:aws:s3tables:::bucket/wh/view/*"]:
            hp(pol(sd("Allow", [tact], [res])), [A("s3:GetObject", "wh", "uuid1"), A("s3:GetObject", "wh", "uuid1/data/f"), A("s3:PutObject", "wh", "uuid1/x"),
                                                  A("s3:ListBucket", "wh"), A("s3:DeleteObject", "wh", "uuid1"), A("s3:AbortMultipartUpload", "wh", "uuid1/x"),
                                                  A("s3:ListMultipartUploadParts", "wh", "uuid1"), A(tact.replace("*", "GetTable"), "wh", "table/uuid1"),
                                                  A("s3:GetObject", "", ""), A("s3:GetObject", "wh", ""), A("s3tables:GetTable", "wh", "table/t"),
                                                  A("s3tables:CreateWarehouse", "wh"), A("s3tables:CreateTableBucket", "wh"), A("s3tables:ListWarehouses", "wh")])
    hp(pol({"Effect": "Allow", "NotAction": ["s3tables:GetTable"], "Resource": ["arn:aws:s3tables:::*"]}), [A("s3tables:GetTable", "wh", "table/t"), A("s3tables:ListTables", "wh", "")])
    hp(pol(sd("Allow", ["s3tables:GetTableData"], ["arn:aws:s3tables:::bucket/wh/table/*"], {"StringEquals": {"s3tables:namespace": "ns"}})),
       [A("s3:GetObject", "wh", "uuid1", conditions={"namespace": ["ns"]}), A("s3:GetObject", "wh", "uuid1", conditions={"namespace": ["no"]})])
    # implicit actions of s3
    hp(pol(sd("Allow", ["s3:GetObjectVersion"], ["arn:aws:s3:::b1/*"])), [A("s3:GetObject", "b1", "x"), A("s3:GetObjectVersion", "b1", "x"), A("s3:GetObjectAttributes", "b1", "x")])
    # sts
    hp(pol(sd("Allow", ["sts:AssumeRole"], None, {"StringEquals": {"aws:username": "alice"}, "NumericLessThan": {"sts:DurationSeconds": 3600}})),
       [A("sts:AssumeRole", conditions={"username": ["alice"], "DurationSeconds": ["100"]}), A("sts:AssumeRole", conditions={"username": ["bob"], "DurationSeconds": ["100"]}),
        A("sts:AssumeRoleWithWebIdentity"), A("sts:AssumeRole", "b1", "x", conditions={"username": ["alice"], "DurationSeconds": ["5000"]})])
    hp(pol(sd("Allow", ["sts:*"], ["arn:aws:s3:::b1"])), [A("sts:AssumeRole", "zzz")])
    hp(pol(sd("Allow", ["sts:AssumeRole"], None, {"StringEquals": {"s3:prefix": "x"}})), [A("sts:AssumeRole")])
    # vectors
    hp(pol(sd("Allow", ["s3vectors:*"], ["arn:aws:s3:::vb/*"])), [A("s3vectors:GetIndex", "vb", "x"), A("s3vectors:GetIndex", "vb"), A("s3:GetObject", "vb", "x")])
    hp(pol(sd("Allow", ["s3vectors:PutVectors"], ["arn:aws:s3tables:::*"])), [A("s3vectors:PutVectors", "vb")])
    hp(pol(sd("Allow", ["s3vectors:PutVectors"])), [A("s3vectors:PutVectors", "vb")])
    # mixing
    for a, b in [("s3:GetObject", "admin:Heal"), ("admin:Heal", "sts:AssumeRole"), ("kms:Status", "sts:AssumeRole"), ("s3tables:GetTable", "s3vectors:GetIndex"),
                 ("s3:GetObject", "s3tables:GetTable"), ("s3:GetObject", "s3vectors:GetIndex"), ("admin:Heal", "kms:Status"), ("s3:GetObject", "s3express:CreateSession"),
                 ("s3:GetObject", "s3:Foo"), ("admin:Foo", "admin:Heal"), ("admin:*", "kms:*"), ("*", "s3:GetObject"), ("admin:Heal", "*")]:
        hp(pol(sd("Allow", [a, b], ["arn:aws:s3:::b1/*"])), [A(a, "b1", "x"), A(b, "b1", "x")])
        hp(pol({"Effect": "Allow", "NotAction": [a, b], "Resource": ["arn:aws:s3:::b1/*"]}), [A(a, "b1", "x"), A("s3:PutObject", "b1", "x")])
    # the "*" action
    hp(pol(sd("Allow", ["*"])), [A("s3:GetObject", "b1", "x"), A("admin:Heal"), A("kms:Status")])
    hp(pol(sd("Allow", ["*"], ["*"])), [A("s3:GetObject", "b1", "x"), A("admin:Heal")])
    hp(pol(sd("Allow", ["*"], ["*"], {"StringEquals": {"aws:username": "alice"}})), [A("s3:GetObject", "b1", "x")])
    # NotAction / empty
    hp(pol({"Effect": "Allow", "NotAction": ["s3:GetObject"], "Resource": ["arn:aws:s3:::b1/*"]}), [A("s3:GetObject", "b1", "x"), A("s3:PutObject", "b1", "x"), A("s3:Foo", "b1", "x")])
    hp(pol({"Effect": "Deny", "NotAction": ["s3:GetObject"], "Resource": ["arn:aws:s3:::b1/*"]}, sd("Allow", ["s3:*"], ["*"])), [A("s3:GetObject", "b1", "x"), A("s3:PutObject", "b1", "x")])
    hp(pol({"Effect": "Allow", "Action": [], "Resource": ["*"]}), [A("s3:GetObject", "b1", "x")])
    hp(pol({"Effect": "Allow", "Action": ["s3:GetObject"], "Resource": []}), [A("s3:GetObject", "b1", "x")])
    hp(pol({"Effect": "Allow", "Action": ["s3:GetObject"]}), [A("s3:GetObject", "b1", "x")])
    hp(pol({"Effect": "Allow", "Action": "s3:GetObject", "Resource": "arn:aws:s3:::b1/*"}), [A("s3:GetObject", "b1", "x")])
    hp(pol({"Effect": "Allow", "Action": ["s3:GetObject", "s3:GetObject"], "Resource": ["arn:aws:s3:::b1/*", "arn:aws:s3:::b1/*"]}), [A("s3:GetObject", "b1", "x")])
    hp(pol({"Effect": "Allow", "Action": ["s3:GetObject"], "Resource": ["arn:aws:s3:::b1/*", "*arn:aws:s3:::b1/*"]}), [A("s3:GetObject", "b1", "x")])
    hp(pol({"Effect": "Allow", "Action": [1, True, None, 2.5, {"a": 1}, [1, 2], "s3:GetObject", 1000000, 100000, 1e21, 123456789.0], "Resource": ["*"]}), [A("s3:GetObject", "b1", "x")])
    hp(pol({"Effect": "Allow", "Action": 5, "Resource": ["*"]}), [A("s3:GetObject", "b1", "x")])
    hp(pol({"Effect": "Allow", "Action": ["s3:GetObject"], "Resource": 5}), [A("s3:GetObject", "b1", "x")])
    hp(pol({"Effect": "Allow", "Action": ["s3:GetObject"], "Resource": [5]}), [A("s3:GetObject", "b1", "x")])
    hp(pol({"Effect": "Allow", "Action": {"a": 1}, "Resource": ["*"]}), [A("s3:GetObject", "b1", "x")])
    hp(pol({"Effect": "Allow", "Action": None, "Resource": ["*"]}), [A("s3:GetObject", "b1", "x")])
    hp(pol({"Effect": "Allow", "Action": ["s3:GetObject"], "Resource": None}), [A("s3:GetObject", "b1", "x")])
    hp(pol({"Effect": None, "Action": ["s3:GetObject"], "Resource": ["*"]}), [A("s3:GetObject", "b1", "x")])
    hp(pol({"Effect": 5, "Action": ["s3:GetObject"], "Resource": ["*"]}), [A("s3:GetObject", "b1", "x")])
    hp(pol({"Effect": "Allow", "Action": ["s3:GetObject"], "Resource": ["*"], "Sid": 5}), [A("s3:GetObject", "b1", "x")])
    hp(pol({"Effect": "Allow", "Action": ["s3:GetObject"], "Resource": ["*"], "Condition": 5}), [A("s3:GetObject", "b1", "x")])
    hp(pol({"Effect": "Allow", "Action": ["s3:GetObject"], "Resource": ["*"], "Condition": None}), [A("s3:GetObject", "b1", "x")])
    hp(pol({"Effect": "Allow", "Action": ["s3:GetObject"], "Resource": ["*"], "Condition": {"StringEquals": 5}}), [A("s3:GetObject", "b1", "x")])
    hp(pol({"Effect": "Allow", "Action": ["s3:GetObject"], "Resource": ["*"], "Condition": {"StringEquals": {"aws:username": {"a": 1}}}}), [A("s3:GetObject", "b1", "x")])
    hp(pol({"Effect": "Allow", "Action": ["s3:GetObject"], "Resource": ["*"], "Condition": {"StringEquals": {"aws:username": [1.5]}}}), [A("s3:GetObject", "b1", "x")])
    hp(pol({"Effect": "Allow", "Action": ["s3:GetObject"], "Resource": ["*"], "Condition": {"StringEquals": {"aws:username": None}}}), [A("s3:GetObject", "b1", "x")])
    hp(pol({"Effect": "Allow", "Action": ["s3:GetObject"], "Resource": ["*"], "Condition": {"StringEquals": {"aws:username": [None]}}}), [A("s3:GetObject", "b1", "x")])
    hp(dumps({"Version": 5, "Statement": []}), [])
    hp(dumps({"Version": "2012-10-17", "Statement": 5}), [])
    hp(dumps({"Version": "2012-10-17", "Statement": "x"}), [])
    hp(dumps({"Version": "2012-10-17", "Statement": {"Effect": "Allow"}}), [])
    hp(dumps({"Version": "2012-10-17", "Statement": [5]}), [])
    hp(dumps({"Version": "2012-10-17", "Statement": ["x"]}), [])
    hp(dumps({"Version": "2012-10-17", "Statement": [[]]}), [])
    hp(dumps({"ID": 5, "Statement": []}), [])
    hp(dumps({"Statement": [{"Effect": "Allow", "Action": ["s3:GetObject"], "Resource": ["*"], "Foo": 1}]}), [A("s3:GetObject", "b1", "x")])
    hp(dumps({"Statement": [{"Effect": "Allow", "Action": ["s3:GetObject"], "Resource": ["*"], "Principal": "*"}]}), [A("s3:GetObject", "b1", "x")])
    hp(dumps({"Version": "2012-10-17"}), [])
    hp(dumps({"Version": "2012-10-17", "Statement": []}), [A("s3:GetObject", "b1", "x", owner=True)])
    hp(dumps({"Version": "2012-10-17", "Statement": None}), [A("s3:GetObject", "b1", "x", owner=True)])
    hp(dumps({}), [A("s3:GetObject", "b1", "x", owner=True), A("s3:GetObject", "b1", "x")])
    hp(dumps({"Version": "2012-10-17", "Statement": [{"Effect": "Allow", "Action": ["s3:GetObject"], "Resource": ["*"], "Sid": "é\U0001F600"}]}), [A("s3:GetObject", "b1", "x")])
    # owner / deny only
    hp(pol(sd("Deny", ["s3:GetObject"], ["arn:aws:s3:::b1/*"])), [A("s3:GetObject", "b1", "x", owner=True), A("s3:PutObject", "b1", "x", owner=True), A("s3:GetObject", "b1", "x", denyOnly=True),
                                                                   A("s3:PutObject", "b1", "x", denyOnly=True), A("s3:PutObject", "b1", "x")])
    # sid validity / dup statements
    hp(pol(sd("Allow", ["s3:GetObject"], ["*"]), sd("Allow", ["s3:GetObject"], ["*"]), sd("Allow", ["s3:GetObject"], ["*"], Sid="x")), [A("s3:GetObject", "b1", "x")])
    # html characters in strings
    hp(pol(sd("Allow", ["s3:GetObject"], ["arn:aws:s3:::b1/a<b>&c"], {"StringEquals": {"aws:username": "a<b>& "}})), [A("s3:GetObject", "b1", "a<b>&c")])
    # conditions semantic grid (deterministic)
    cond_cases = [
        ("StringEquals", "aws:username", ["alice", "bob"]), ("StringNotEquals", "aws:username", ["alice"]), ("StringEqualsIgnoreCase", "aws:username", ["ALICE"]),
        ("StringNotEqualsIgnoreCase", "aws:username", ["ALICE"]), ("StringLike", "aws:username", ["a*"]), ("StringNotLike", "aws:username", ["a*"]),
        ("ForAnyValue:StringEquals", "aws:groups", ["admins"]), ("ForAllValues:StringEquals", "aws:groups", ["admins", "devs"]), ("ForAllValues:StringLike", "aws:groups", ["a*", "d*"]),
        ("ForAnyValue:StringLike", "aws:groups", ["a*"]), ("ForAllValues:StringNotEquals", "aws:groups", ["admins"]), ("ForAnyValue:StringNotEquals", "aws:groups", ["admins"]),
        ("ForAllValues:StringNotLike", "aws:groups", ["a*"]), ("ForAnyValue:StringNotLike", "aws:groups", ["a*"]), ("ForAllValues:StringEqualsIgnoreCase", "aws:groups", ["ADMINS"]),
        ("StringEquals", "aws:username", ["${aws:username}"]), ("StringLike", "s3:prefix", ["home/${aws:username}/*"]), ("StringEquals", "s3:x-amz-server-side-encryption", ["AES256"]),
        ("BinaryEquals", "aws:username", ["YWxpY2U="]), ("IpAddress", "aws:SourceIp", ["10.0.0.0/8", "192.168.0.0/16"]), ("NotIpAddress", "aws:SourceIp", ["10.0.0.0/8"]),
        ("ForAllValues:IpAddress", "aws:SourceIp", ["10.0.0.0/8"]), ("IpAddress", "aws:SourceIp", ["::1"]), ("IpAddress", "aws:SourceIp", ["10.1.2.3"]),
        ("IpAddress", "aws:SourceIp", ["::ffff:10.0.0.0/104"]), ("IpAddress", "aws:SourceIp", ["2001:db8::/32"]), ("NotIpAddress", "aws:SourceIp", ["::/0"]),
        ("Bool", "aws:SecureTransport", ["true"]), ("Bool", "aws:SecureTransport", ["false"]), ("Null", "aws:username", ["true"]), ("Null", "s3:prefix", ["false"]),
        ("NumericEquals", "s3:max-keys", [5]), ("NumericNotEquals", "s3:max-keys", ["5"]), ("NumericLessThan", "s3:max-keys", [10]), ("NumericLessThanEquals", "s3:max-keys", [10]),
        ("NumericGreaterThan", "s3:max-keys", [3]), ("NumericGreaterThanEquals", "s3:max-keys", [5]), ("NumericGreaterThanIfExists", "s3:max-keys", [3]),
        ("DateEquals", "aws:CurrentTime", ["2023-11-14T22:13:20Z"]), ("DateNotEquals", "aws:CurrentTime", ["2023-11-14T22:13:20Z"]), ("DateLessThan", "aws:CurrentTime", ["2030-01-01T00:00:00Z"]),
        ("DateLessThanEquals", "aws:CurrentTime", ["2023-11-14T22:13:20Z"]), ("DateGreaterThan", "aws:CurrentTime", ["2020-01-01T00:00:00Z"]),
        ("DateGreaterThanEquals", "aws:CurrentTime", ["2023-11-14T22:13:20Z"]), ("DateEquals", "aws:CurrentTime", ["2023-11-15T00:13:20+02:00"]),
        ("NumericEquals", "aws:EpochTime", [1700000000]), ("ForAnyValue:NumericEquals", "s3:max-keys", [5]), ("ForAllValues:Bool", "aws:SecureTransport", ["true"]),
    ]
    req_sets = [
        {}, {"username": ["alice"]}, {"username": ["bob"]}, {"username": ["ALICE"]}, {"username": [""]}, {"groups": ["admins"]}, {"groups": ["admins", "devs"]}, {"groups": ["devs", "x"]},
        {"groups": []}, {"SourceIp": ["10.1.2.3"]}, {"SourceIp": ["10.1.2.3", "8.8.8.8"]}, {"SourceIp": ["bad"]}, {"SourceIp": ["::1"]}, {"SourceIp": []},
        {"SourceIp": ["::ffff:10.1.2.3"]}, {"SourceIp": ["2001:db8::5"]}, {"SourceIp": ["010.1.2.3"]},
        {"SecureTransport": ["true"]}, {"SecureTransport": ["false"]}, {"SecureTransport": ["TRUE"]}, {"max-keys": ["5"]}, {"max-keys": ["7", "1"]}, {"max-keys": ["x"]}, {"max-keys": []},
        {"max-keys": [""]}, {"max-keys": ["+5"]}, {"max-keys": ["05"]}, {"CurrentTime": ["2023-11-14T22:13:20Z"]}, {"CurrentTime": ["2023-11-14T22:13:20+00:00"]}, {"CurrentTime": ["x"]},
        {"CurrentTime": ["2023-11-14T22:13:20.123Z"]}, {"CurrentTime": ["2023-11-14T22:13:21Z"]}, {"CurrentTime": ["2023-11-14T20:13:20-02:00"]}, {"EpochTime": ["1700000000"]},
        {"prefix": ["home/alice/x"], "username": ["alice"]}, {"prefix": ["home/bob/x"], "username": ["alice"]}, {"prefix": [""]}, {"x-amz-server-side-encryption": ["AES256"]},
        {"X-Amz-Server-Side-Encryption": ["AES256"]}, {"X-Amz-Server-Side-Encryption": ["aws:kms"]}, {"username": ["alice"], "prefix": []},
    ]
    for op, key, vals in cond_cases:
        doc = pol(sd("Allow", ["s3:ListBucket", "s3:GetObject", "s3:PutObject"], ["arn:aws:s3:::*"], {op: {key: vals}}))
        deny = pol(sd("Allow", ["s3:*"], ["*"]), sd("Deny", ["s3:*"], ["*"], {op: {key: vals}}))
        for d in (doc, deny):
            hp(d, [A("s3:GetObject", "b1", "x", conditions=r) for r in req_sets])
    # condition key validation per action
    for act in ["s3:GetObject", "s3:PutObject", "s3:ListBucket", "s3:*", "s3:Get*", "s3:DeleteObject", "s3:ListAllMyBuckets", "s3:GetBucketLocation", "s3:PutObjectTagging",
                "s3:GetObjectTagging", "s3:BypassGovernanceRetention", "s3:PutObjectRetention", "s3:CreateBucket", "s3:?*", "*", "s3:PutBucketTagging"]:
        for key in ["s3:prefix", "s3:versionid", "s3:ExistingObjectTag/x", "s3:RequestObjectTag/x", "s3:RequestObjectTagKeys", "s3:x-amz-copy-source", "s3:max-keys", "aws:username",
                    "s3:object-lock-mode", "s3:LocationConstraint", "s3tables:namespace", "sts:DurationSeconds", "s3:x-amz-metadata-directive", "s3:delimiter", "jwt:sub", "s3express:SessionMode"]:
            hp(pol(sd("Allow", [act], ["arn:aws:s3:::*"], {"StringEquals": {key: "x"}})), [A(act.replace("*", "GetObject").replace("?", "G"), "b1", "o", conditions={"prefix": ["x"]})])
    for act in ["admin:Heal", "admin:*", "admin:ListUsers"]:
        for key in ["aws:username", "s3:prefix", "svc:DurationSeconds", "sts:DurationSeconds", "jwt:sub", "ldap:user", "s3:versionid", "aws:SourceIp"]:
            hp(pol(sd("Allow", [act], None, {"StringEquals": {key: "x"}})), [A(act.replace("*", "Heal"))])
    for act in ["s3tables:GetTable", "s3tables:*", "s3tables:CreateTable", "s3tables:ListTables", "s3tables:CreateTableBucket", "s3tables:GetTableBucket", "s3tables:RegisterTable", "s3tables:CreateView",
                "s3tables:PutTableBucketEncryption", "s3tables:GetConfig", "s3tables:TagResource"]:
        for key in ["s3tables:namespace", "s3tables:tableName", "s3tables:viewName", "s3tables:KMSKeyArn", "s3tables:SSEAlgorithm", "s3tables:registerLocation", "aws:username", "s3:prefix"]:
            hp(pol(sd("Allow", [act], ["arn:aws:s3tables:::*"], {"StringEquals": {key: "x"}})), [A(act.replace("*", "GetTable"), "wh", "")])
    for act in ["s3vectors:GetIndex", "s3vectors:*"]:
        for key in ["aws:username", "s3:prefix", "s3:max-keys"]:
            hp(pol(sd("Allow", [act], ["arn:aws:s3:::*"], {"StringEquals": {key: "x"}})), [A("s3vectors:GetIndex", "vb", "")])
    for act in ["sts:AssumeRole", "sts:*"]:
        for key in ["aws:username", "s3:prefix", "sts:DurationSeconds", "aws:SecureTransport", "svc:DurationSeconds", "ldap:user", "jwt:sub", "aws:SourceIp"]:
            hp(pol(sd("Allow", [act], None, {"StringEquals": {key: "x"}})), [A("sts:AssumeRole")])
    # Sid and ID
    hp(dumps({"ID": "id1", "Version": "2012-10-17", "Statement": [sd("Allow", ["s3:GetObject"], ["*"], Sid="s1")]}), [A("s3:GetObject", "b", "o")])
    for h in H:
        add(h)


def gen_bucket_handwritten():
    def bp(text, args, bucket="b1"):
        add({"op": "bucketpolicy", "policy": text, "bucket": bucket, "args": args})
    base = {"Effect": "Allow", "Principal": {"AWS": ["*"]}, "Action": ["s3:GetObject"], "Resource": ["arn:aws:s3:::b1/*"]}
    d = lambda *s: dumps({"Version": "2012-10-17", "Statement": list(s)})
    bp(d(base), [A("s3:GetObject", "b1", "x", account="anyone"), A("s3:GetObject", "b2", "x", account="anyone"), A("s3:PutObject", "b1", "x", account="anyone"),
                 A("s3:GetObject", "b1", "x", account="anyone", owner=True)])
    bp(d(dict(base, Principal="*")), [A("s3:GetObject", "b1", "x", account="")])
    bp(d(dict(base, Principal="alice")), [A("s3:GetObject", "b1", "x")])
    bp(d(dict(base, Principal={"AWS": "arn:aws:iam::*:user/a*"})), [A("s3:GetObject", "b1", "x", account="arn:aws:iam::1:user/alice")])
    bp(d(dict(base, Principal={"AWS": ["a?ice", "bob"]})), [A("s3:GetObject", "b1", "x", account="alice"), A("s3:GetObject", "b1", "x", account="bob"), A("s3:GetObject", "b1", "x", account="a")])
    bp(d(dict(base, Principal={"AWS": ["a?"]})), [A("s3:GetObject", "b1", "x", account="a")])
    bp(d(dict(base, Principal={"AWS": "*", "Federated": "x"})), [A("s3:GetObject", "b1", "x")])
    bp(d(dict(base, Principal={"AWS": "*"}), dict(base, Effect="Deny", Principal="*", Resource=["arn:aws:s3:::b1/priv/*"])),
       [A("s3:GetObject", "b1", "priv/x"), A("s3:GetObject", "b1", "pub/x"), A("s3:GetObject", "b1", "priv/x", owner=True)])
    bp(d(dict(base, Action=["s3:ListBucket"], Resource=["arn:aws:s3:::b1"])), [A("s3:ListBucket", "b1"), A("s3:ListBucket", "b1", "x")])
    bp(d(dict(base, Action=["s3:ListBucket"], Resource=["arn:aws:s3:::b1/*"])), [A("s3:ListBucket", "b1")])
    bp(d(dict(base, Action=["s3:GetObject"], Resource=["arn:aws:s3:::b1"])), [A("s3:GetObject", "b1", "x")])
    bp(d(dict(base, Action=["s3:GetObject", "s3:ListBucket"], Resource=["arn:aws:s3:::b1/*"])), [A("s3:ListBucket", "b1")])
    bp(d(dict(base, Action=["s3:*"], Resource=["arn:aws:s3:::b1", "arn:aws:s3:::b1/*"])), [A("s3:DeleteBucket", "b1"), A("s3:GetObject", "b1", "x")])
    bp(d(dict(base, Action=["s3:*"], Resource=["arn:aws:s3:::b1/*"])), [A("s3:DeleteBucket", "b1"), A("s3:GetObject", "b1", "x")])
    bp(d(dict(base, Action=["s3:*"], Resource=["*"])), [A("s3:DeleteBucket", "b1"), A("s3:GetObject", "b1", "x")])
    bp(d(dict(base, Action=["s3:*"], Resource=["arn:aws:s3:::*"])), [A("s3:DeleteBucket", "b1")], bucket="b1")
    bp(d(dict(base, Resource=["arn:aws:s3:::b2/*"])), [A("s3:GetObject", "b2", "x")])
    bp(d(dict(base, Resource=["arn:aws:s3:::b1x/*"])), [A("s3:GetObject", "b1x", "x")])
    bp(d(dict(base, Resource=["arn:aws:s3:::b*/*"])), [A("s3:GetObject", "b1x", "x")])
    bp(d(dict(base, Resource=["arn:aws:s3:::b?/*"])), [A("s3:GetObject", "b1", "x")])
    bp(d(dict(base, Resource=["arn:aws:s3:::*"])), [A("s3:GetObject", "b1", "x")])
    bp(d(dict(base, Resource=["*"])), [A("s3:GetObject", "b1", "x")])
    bp(d(dict(base, Resource=["arn:aws:s3:::b1*"])), [A("s3:GetObject", "b1", "x")])
    bp(d(dict(base, Resource=["arn:aws:s3:::example*a/*"])), [A("s3:GetObject", "example-east-a", "x")], bucket="example22")
    bp(d(dict(base, Resource=["arn:aws:s3:::example*a/x"])), [A("s3:GetObject", "example22", "x")], bucket="example22")
    bp(d(dict(base, Resource=["arn:aws:s3:::abc*c"])), [A("s3:GetObject", "abcd", "x")], bucket="abcd")
    bp(d({"Effect": "Allow", "Principal": "*", "NotAction": ["s3:PutObject"], "Resource": ["arn:aws:s3:::b1/*"]}), [A("s3:GetObject", "b1", "x"), A("s3:PutObject", "b1", "x")])
    bp(d({"Effect": "Allow", "Principal": "*", "Action": ["s3:GetObject"], "NotResource": ["arn:aws:s3:::b1/priv/*"]}), [A("s3:GetObject", "b1", "x"), A("s3:GetObject", "b1", "priv/x")])
    bp(d({"Effect": "Allow", "Principal": "*", "Action": ["s3:ListBucket"], "NotResource": ["arn:aws:s3:::b1"]}), [A("s3:ListBucket", "b1")])
    bp(d({"Effect": "Allow", "Principal": "*", "Action": ["s3:GetObject"], "Resource": ["arn:aws:s3:::b1/*"], "NotResource": ["arn:aws:s3:::b1/x"]}), [])
    bp(d({"Effect": "Allow", "Principal": "*", "Action": ["s3:GetObject"], "NotAction": ["s3:PutObject"], "Resource": ["arn:aws:s3:::b1/*"]}), [])
    bp(d({"Effect": "Allow", "Principal": "*", "Action": [], "Resource": ["arn:aws:s3:::b1/*"]}), [])
    bp(d({"Effect": "Allow", "Principal": "*", "Action": ["s3:GetObject"], "Resource": []}), [])
    bp(d({"Effect": "Allow", "Principal": "*", "Action": ["s3:GetObject"]}), [])
    bp(d({"Effect": "Allow", "Action": ["s3:GetObject"], "Resource": ["arn:aws:s3:::b1/*"]}), [])
    bp(d({"Effect": "Allow", "Principal": "*", "Action": ["admin:Heal"], "Resource": ["arn:aws:s3:::b1/*"]}), [A("admin:Heal", "b1", "x")])
    bp(d({"Effect": "Allow", "Principal": "*", "Action": ["s3tables:GetTable"], "Resource": ["arn:aws:s3:::b1/*"]}), [])
    bp(d({"Effect": "Allow", "Principal": "*", "Action": ["s3:GetObject"], "Resource": ["arn:aws:s3tables:::b1/*"]}), [])
    bp(d({"Effect": "Allow", "Principal": "*", "Action": ["s3:GetObject"], "Resource": ["arn:minio:kms:::b1"]}), [])
    bp(d({"Effect": "Allow", "Principal": "*", "Action": ["s3:GetObject"], "Resource": ["arn:aws:s3:::b1/*"], "Condition": {"StringEquals": {"s3:prefix": "x"}}}), [])
    bp(d({"Effect": "Allow", "Principal": "*", "Action": ["s3:ListBucket"], "Resource": ["arn:aws:s3:::b1"], "Condition": {"StringLike": {"s3:prefix": ["pub/*"]}}}),
       [A("s3:ListBucket", "b1", conditions={"prefix": ["pub/a"]}), A("s3:ListBucket", "b1", conditions={"prefix": ["priv/a"]}), A("s3:ListBucket", "b1")])
    bp(d({"Effect": "Allow", "Principal": "*", "Action": ["s3:GetObject"], "Resource": ["arn:aws:s3:::b1/${aws:username}/*"]}),
       [A("s3:GetObject", "b1", "alice/x", conditions={"username": ["alice"]}), A("s3:GetObject", "b1", "bob/x", conditions={"username": ["alice"]})])
    bp(d({"Effect": "Allow", "Principal": "*", "Action": ["s3:GetObject"], "Resource": ["arn:aws:s3:::b1/*"], "Condition": {"IpAddress": {"aws:SourceIp": ["10.0.0.0/8"]}}}),
       [A("s3:GetObject", "b1", "x", conditions={"SourceIp": ["10.1.1.1"]}), A("s3:GetObject", "b1", "x", conditions={"SourceIp": ["8.8.8.8"]})])
    bp(d({"Effect": "Allow", "Principal": "*", "Action": ["s3:GetObject"], "Resource": ["arn:aws:s3:::b1/*"], "Condition": {"IpAddress": {"s3:prefix": ["10.0.0.0/8"]}}}), [])
    bp(d({"Effect": "Allow", "Principal": "*", "Action": ["s3:GetObject"], "Resource": ["arn:aws:s3:::b1/*"], "Sid": "s1"}, {"Effect": "Allow", "Principal": "*", "Action": ["s3:GetObject"], "Resource": ["arn:aws:s3:::b1/*"], "Sid": "s2"}), [])
    bp(dumps({"Version": "2012-10-17", "Statement": []}), [A("s3:GetObject", "b1", "x", owner=True)])
    bp(dumps({"Version": "2012-10-17"}), [])
    bp(dumps({"Statement": [base]}), [A("s3:GetObject", "b1", "x")])
    bp(dumps({"Version": "2008-10-17", "Statement": [base]}), [])
    bp(dumps({"ID": "x", "Version": "2012-10-17", "Statement": [base], "Foo": 1}), [])
    bp(dumps({"Version": "2012-10-17", "Statement": [dict(base, Foo=1)]}), [])
    bp(dumps({"Version": "2012-10-17", "Statement": [base]}) + " ", [A("s3:GetObject", "b1", "x")])
    bp(" " + dumps({"Version": "2012-10-17", "Statement": [base]}) + "{}", [])
    bp(dumps({"Version": "2012-10-17", "Statement": None}), [])
    bp("[]", [])
    bp("null", [])
    bp('"x"', [])


def main():
    gen_syntax_cases()
    gen_handwritten()
    gen_bucket_handwritten()
    gen_wildcard_cases()
    gen_resource_cases()
    gen_claims_cases()
    gen_sprint_cases()
    gen_probe_cases()
    gen_policy_cases(int(sys.argv[3]) if len(sys.argv) > 3 else 9000)
    gen_big_policy_cases(150)
    gen_merge_cases(300)
    gen_bucket_policy_cases(1200)
    with open(OUT, "w", encoding="utf-8", newline="\n") as f:
        f.write(json.dumps({"op": "static"}) + "\n")
        for c in cases:
            f.write(json.dumps(c, separators=(",", ":"), ensure_ascii=False) + "\n")
    print("cases:", len(cases) + 1, file=sys.stderr)


main()
