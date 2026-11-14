"""Compare the raw probe outputs of xml_oracle.sh: go.json vs rust.json (same requests, fresh servers) and the cross-loads
goonrust.json (Go reading Rust-written drives) vs rust.json, rustongo.json (Rust reading Go-written drives) vs go.json.
Volatile values (timestamps, ids, versions) are masked; everything else must be byte-identical, including Content-Length."""
import json
import re
import sys
from difflib import SequenceMatcher

d = sys.argv[1]
MASKS = [
    (re.compile(r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(\.\d+)?Z"), "<TS>"),
    (re.compile(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}"), "<UUID>"),
    (re.compile(r"<(RequestId|HostId)>[^<]*</\1>"), r"<\1>MASK</\1>"),
    (re.compile(r"<UploadId>[^<]*</UploadId>"), "<UploadId>MASK</UploadId>"),
    (re.compile(r"<ID>[0-9a-f]{64}</ID>"), "<ID>OWNERID</ID>"),
]
HDR_MASK = {"etag"}  # multipart / SSE etags differ per upload id only when random; keep them, they are content derived


UM = re.compile(r"<UserMetadata>(.*?)</UserMetadata>", re.S)
UMI = re.compile(r"<([^>/]+)>.*?</\1>", re.S)


def sort_um(m):
    # Go fills UserMetadata from a map: the order of its children is random, compare them as a set
    return "<UserMetadata>" + "".join(sorted(x.group(0) for x in UMI.finditer(m.group(1)))) + "</UserMetadata>"


def mask(s):
    for rx, rep in MASKS:
        s = rx.sub(rep, s)
    s = re.sub(r"https://s3lite-(go|rust)-\w+:9000", "https://HOST:9000", s)
    return UM.sub(sort_um, s)


def framing_only(a, b):
    """Go's gzhttp answers a compressed body with Content-Length, the Rust one chunked: same bytes for the client."""
    drop = ("content-length", "transfer-encoding")
    return ({k: v for k, v in a.items() if k not in drop} == {k: v for k, v in b.items() if k not in drop}
            and a.get("content-encoding") == "gzip" == b.get("content-encoding"))


def load(n):
    try:
        return json.load(open("%s/%s.json" % (d, n)))
    except Exception as e:  # noqa
        print("!! cannot load %s.json: %s" % (n, e))
        return None


def show(a, b):
    sm = SequenceMatcher(None, a, b, autojunk=False)
    parts = []
    for op, i1, i2, j1, j2 in sm.get_opcodes():
        if op != "equal":
            parts.append("    %s: go/ref=%r  other=%r" % (op, a[max(0, i1 - 20):i2 + 20][:200], b[max(0, j1 - 20):j2 + 20][:200]))
    return "\n".join(parts[:6])


def cmp(ref_name, oth_name, only_reads=False):
    ref, oth = load(ref_name), load(oth_name)
    if ref is None or oth is None:
        return 1
    bad = same = framing = 0
    print("=== %s (reference) vs %s" % (ref_name, oth_name))
    for k in sorted(ref):
        if only_reads and not (k.startswith("get_") or k.startswith("head_") or k.startswith("err_")):
            continue
        if k not in oth:
            print("MISSING in %s: %s" % (oth_name, k))
            bad += 1
            continue
        a, b = ref[k], oth[k]
        ha = {h: v for h, v in a["headers"].items() if h not in ("x-amz-version-id", "etag") or not only_reads}
        hb = {h: v for h, v in b["headers"].items() if h not in ("x-amz-version-id", "etag") or not only_reads}
        ha, hb = {h: mask(v) for h, v in ha.items()}, {h: mask(v) for h, v in hb.items()}
        ba, bb = mask(a["body"]), mask(b["body"])
        if a["status"] == b["status"] and ha != hb and ba == bb and framing_only(ha, hb):
            framing += 1
            ha = hb
        if a["status"] != b["status"] or ha != hb or ba != bb:
            bad += 1
            print("DIFF %s: status %s/%s" % (k, a["status"], b["status"]))
            if ha != hb:
                print("    headers go/ref=%s\n            other=%s" % (ha, hb))
            if ba != bb:
                print(show(ba, bb))
        else:
            same += 1
    print("%d identical, %d different (%d of the identical differ only in gzip framing: Content-Length vs chunked)" % (same, bad, framing))
    return bad


bad = cmp("go", "rust")
bad += cmp("rust", "goonrust", only_reads=True)
bad += cmp("go", "rustongo", only_reads=True)
sys.exit(1 if bad else 0)
