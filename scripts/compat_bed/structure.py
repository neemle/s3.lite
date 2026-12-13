"""The structural differences between the drives the two servers write that have a stated reason. The bed compares what the
same operations leave on empty drives written by the original and by this server; every difference that is not listed here
fails the bed. Adding to the list is a decision about compatibility, not about the bed."""
import re

import disk

ABSENT = "<absent>"
_META = "x-%s-internal-" % disk.SYS.split(".")[1]
_SYS = "^/" + re.escape(disk.SYS)
_VERSION = r"/xl\.meta\+*/versions\[0\]/"


def diff(a, b, path="", out=None):
    """flat list of (path, original, ours); lists of objects of one length are compared item by item"""
    out = [] if out is None else out
    if isinstance(a, dict) and isinstance(b, dict):
        for k in sorted(set(a) | set(b), key=str):
            diff(a.get(k, ABSENT), b.get(k, ABSENT), path + "/" + str(k), out)
    elif isinstance(a, list) and isinstance(b, list) and len(a) == len(b) and a and all(isinstance(x, dict) for x in a + b):
        for i, (x, y) in enumerate(zip(a, b)):
            diff(x, y, "%s[%d]" % (path, i), out)
    elif a != b:
        out.append((path or "/", a, b))
    return out


def only(original=(), ours=()):
    """two lists of names that differ by exactly these (case ignored), the rest in the same order"""
    def test(a, b):
        if not isinstance(a, list) or not isinstance(b, list):
            return False
        low_a, low_b = [str(x).lower() for x in a], [str(x).lower() for x in b]
        return (sorted(x for x in low_a if x not in low_b) == sorted(original)
                and sorted(x for x in low_b if x not in low_a) == sorted(ours)
                and [x for x in low_a if x in low_b] == [x for x in low_b if x in low_a])
    return test


def original_only(a, b):
    return a != ABSENT and b == ABSENT


def ours_only(a, b):
    return a == ABSENT and b != ABSENT


KNOWN = [
    {"path": _SYS + r"/multipart/[0-9a-f]{64}/[^/]+" + _VERSION + "MetaSys",
     "fits": only(ours=[_META + "multipart-v1-bucket", _META + "multipart-v1-object"]),
     "why": "the names of a pending upload, which a bucket-wide ListMultipartUploads needs; the original ignores the keys and "
            "they are gone from the completed object"},
    {"path": _SYS + r"/buckets/cfg/\.metadata\.bin/xl\.meta/record/msgpack/CorsConfig(XML|UpdatedAt)",
     "fits": ours_only,
     "why": "the data set stores a bucket CORS configuration here, which the original server does not have"},
    {"path": _SYS + r"/buckets/cfg/\.metadata\.bin/xl\.meta/record/key order",
     "fits": only(ours=["corsconfigupdatedat", "corsconfigxml"]),
     "why": "the same two keys"},
    {"path": "^/comp/ssec\\.txt" + _VERSION + "MetaSys",
     "fits": only(original=[_META + "actual-size", _META + "compression"]),
     "why": "SSE-C data is never compressed here: replication sends it as stored, without the compression keys"},
    {"path": "^/lock/(compliance|default)" + _VERSION + "MetaSys",
     "fits": only(ours=[_META + "objectlock-retention-timestamp"]),
     "why": "the time of a retention, which orders replicated updates of it; the original ignores the key"},
    {"path": "^/lock/hold-[ab]" + _VERSION + "MetaSys",
     "fits": only(ours=[_META + "objectlock-legalhold-timestamp", _META + "objectlock-retention-timestamp"]),
     "why": "the default retention applies beside a legal hold, and each carries its time"},
    {"path": "^/lock/hold-[ab]" + _VERSION + "MetaUsr",
     "fits": only(ours=["x-amz-object-lock-mode", "x-amz-object-lock-retain-until-date"]),
     "why": "a legal hold on a request does not drop the default retention of the bucket, which the original does"},
    {"path": "^/repl/replicated" + _VERSION + "MetaSys",
     "fits": only(original=[_META + "replication-status", _META + "replication-timestamp"]),
     "why": "an original server cannot be added as a replication target of this one, so nothing is replicated (DOS-308)"},
    {"path": "^/repl/replicated" + _VERSION + "MetaUsr",
     "fits": only(original=["x-amz-replication-status"]),
     "why": "the same: no replication target"},
    {"path": _SYS + r"/config/iam/groups/[^/]+/members\.json/xl\.meta/record/json/memberGrants",
     "fits": ours_only,
     "why": "when each member was added, which tells a membership given after a user's removal from one before it"},
    {"path": _SYS + r"/config/iam/groups/[^/]+/members\.json/xl\.meta/record/key order",
     "fits": only(ours=["membergrants"]),
     "why": "the same key"},
    {"path": _SYS + r"/config/config\.json/xl\.meta/record/json/(browser|callhome|lambda_webhook|subnet)",
     "fits": original_only,
     "why": "sub-systems of features this server does not have; the original takes their defaults when they are absent, and a "
            "save here keeps what it stored"},
    {"path": _SYS + r"/config/config\.json/xl\.meta/record/key order",
     "fits": only(original=["browser", "callhome", "lambda_webhook", "subnet"]),
     "why": "the same sub-systems"},
]


def unexplained(differences):
    return [d for d in differences
            if not any(re.fullmatch(k["path"].lstrip("^"), d[0]) and k["fits"](d[1], d[2]) for k in KNOWN)]
