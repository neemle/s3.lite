"""Hand-built aws-chunked PUT bodies against the server: the signed and unsigned streaming decoders of the PUT path.
aws-cli over plain http sends ordinary signed bodies for files, so the streaming decoders need their own client.
Modes: signed (STREAMING-AWS4-HMAC-SHA256-PAYLOAD), signed-trailer (..-PAYLOAD-TRAILER), unsigned-trailer
(STREAMING-UNSIGNED-PAYLOAD-TRAILER). Plus negative cases (bad chunk/trailer signature, wrong checksum, wrong decoded length,
truncation). Also UploadPart over aws-chunked. Env: EP, AK, SK. Prints PASS/FAIL lines and SUMMARY."""
import base64, datetime, hashlib, hmac, os, sys, zlib
from urllib.parse import urlparse
import requests

try:
    import crc32c as _crc32c
except ImportError:  # pragma: no cover
    _crc32c = None

EP, AK, SK = os.environ["EP"], os.environ["AK"], os.environ["SK"]
HOST = urlparse(EP).netloc
REGION = "us-east-1"
P = F = 0


def res(name, cond, why=""):
    global P, F
    if cond:
        P += 1
        print("PASS", name, flush=True)
    else:
        F += 1
        print("FAIL", name, "::", str(why)[:300].replace("\n", " "), flush=True)


def sha(b):
    return hashlib.sha256(b).hexdigest()


def hm(k, m):
    return hmac.new(k, m.encode(), hashlib.sha256).digest()


def signing_key(date):
    return hm(hm(hm(hm(("AWS4" + SK).encode(), date), REGION), "s3"), "aws4_request")


def checksum(alg, data):
    if alg == "crc32":
        return base64.b64encode(zlib.crc32(data).to_bytes(4, "big")).decode()
    if alg == "crc32c":
        return base64.b64encode(_crc32c.crc32c(data).to_bytes(4, "big")).decode()
    return base64.b64encode(hashlib.new(alg, data).digest()).decode()


def seed_signature(method, path, query, headers, payload_hash, amz_date):
    names = sorted(headers)
    canon_h = "".join(f"{n}:{headers[n].strip()}\n" for n in names)
    creq = "\n".join([method, path, query, canon_h, ";".join(names), payload_hash])
    scope = f"{amz_date[:8]}/{REGION}/s3/aws4_request"
    sts = "\n".join(["AWS4-HMAC-SHA256", amz_date, scope, sha(creq.encode())])
    sig = hmac.new(signing_key(amz_date[:8]), sts.encode(), hashlib.sha256).hexdigest()
    return sig, scope, ";".join(names)


def build(mode, data, chunk, alg="crc32c", tamper=None, decoded_len=None):
    """Returns (headers, body, path-independent state) for a streaming PUT of `data`."""
    now = datetime.datetime.now(datetime.timezone.utc)
    amz_date = now.strftime("%Y%m%dT%H%M%SZ")
    payload = {"signed": "STREAMING-AWS4-HMAC-SHA256-PAYLOAD", "signed-trailer": "STREAMING-AWS4-HMAC-SHA256-PAYLOAD-TRAILER",
               "unsigned-trailer": "STREAMING-UNSIGNED-PAYLOAD-TRAILER"}[mode]
    hdr = {"host": HOST, "x-amz-content-sha256": payload, "x-amz-date": amz_date, "content-encoding": "aws-chunked",
           "x-amz-decoded-content-length": str(len(data) if decoded_len is None else decoded_len)}
    trailer = mode.endswith("trailer")
    if trailer:
        hdr["x-amz-trailer"] = f"x-amz-checksum-{alg}"
    return hdr, payload, amz_date


def encode_body(mode, data, chunk, alg, prev_sig, amz_date, tamper):
    scope = f"{amz_date[:8]}/{REGION}/s3/aws4_request"
    key = signing_key(amz_date[:8])
    out = bytearray()
    chunks = [data[i:i + chunk] for i in range(0, len(data), chunk)]
    cks = checksum(alg, data) if mode.endswith("trailer") else None
    if tamper == "bad-checksum" and cks:
        cks = checksum(alg, data + b"x")
    for idx, c in enumerate(chunks + [b""]):
        if mode == "unsigned-trailer":
            out += f"{len(c):x}\r\n".encode() + c + (b"\r\n" if c else b"")
            continue
        sts = "\n".join(["AWS4-HMAC-SHA256-PAYLOAD", amz_date, scope, prev_sig, sha(b""), sha(c)])
        sig = hmac.new(key, sts.encode(), hashlib.sha256).hexdigest()
        if tamper == "bad-chunk-sig" and idx == len(chunks) // 2:
            sig = "0" * 64
        prev_sig = sig
        out += f"{len(c):x};chunk-signature={sig}\r\n".encode() + c + (b"\r\n" if c else b"")
    if mode == "unsigned-trailer":
        out += f"x-amz-checksum-{alg}:{cks}\r\n\r\n".encode()
    elif mode == "signed-trailer":
        t = f"x-amz-checksum-{alg}:{cks}\n"
        sts = "\n".join(["AWS4-HMAC-SHA256-TRAILER", amz_date, scope, prev_sig, sha(t.encode())])
        tsig = hmac.new(key, sts.encode(), hashlib.sha256).hexdigest()
        if tamper == "bad-trailer-sig":
            tsig = "f" * 64
        out += f"x-amz-checksum-{alg}:{cks}\r\nx-amz-trailer-signature:{tsig}\r\n\r\n".encode()
    elif mode == "signed":
        out += b"\r\n"  # the final zero chunk is followed by an empty line
    return bytes(out)


def put(path, mode, data, chunk, alg="crc32c", tamper=None, decoded_len=None, query=""):
    hdr, payload, amz_date = build(mode, data, chunk, alg, tamper, decoded_len)
    sig, scope, signed = seed_signature("PUT", path, query, hdr, payload, amz_date)
    hdr["authorization"] = f"AWS4-HMAC-SHA256 Credential={AK}/{scope}, SignedHeaders={signed}, Signature={sig}"
    body = encode_body(mode, data, chunk, alg, sig, amz_date, tamper)
    if tamper == "truncate":
        body = body[: max(1, len(body) // 2)]
    hdr.pop("host")
    return requests.put(EP + path + (("?" + query) if query else ""), headers=hdr, data=body, timeout=120)


def get(path):
    now = datetime.datetime.now(datetime.timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    hdr = {"host": HOST, "x-amz-content-sha256": sha(b""), "x-amz-date": now}
    sig, scope, signed = seed_signature("GET", path, "", hdr, sha(b""), now)
    hdr["authorization"] = f"AWS4-HMAC-SHA256 Credential={AK}/{scope}, SignedHeaders={signed}, Signature={sig}"
    hdr.pop("host")
    return requests.get(EP + path, headers=hdr, timeout=120)


def mk_bucket(b):
    now = datetime.datetime.now(datetime.timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    hdr = {"host": HOST, "x-amz-content-sha256": sha(b""), "x-amz-date": now}
    sig, scope, signed = seed_signature("PUT", f"/{b}", "", hdr, sha(b""), now)
    hdr["authorization"] = f"AWS4-HMAC-SHA256 Credential={AK}/{scope}, SignedHeaders={signed}, Signature={sig}"
    hdr.pop("host")
    return requests.put(f"{EP}/{b}", headers=hdr).status_code


B = "chunked-b"
res("make-bucket", mk_bucket(B) in (200, 409))
sizes = [("empty", 0), ("one", 1), ("small", 1000), ("64k", 65536), ("64kp1", 65537), ("1Mp13", 1024 * 1024 + 13), ("12M", 12 * 1024 * 1024)]
modes = [("signed", "crc32c"), ("signed-trailer", "crc32c"), ("signed-trailer", "sha256"), ("unsigned-trailer", "crc32"),
         ("unsigned-trailer", "crc32c"), ("unsigned-trailer", "sha256")]
for mode, alg in modes:
    for sname, size in sizes:
        for chunk in (65536, 8000, 1024 * 1024):
            if size > 65537 and chunk == 8000:
                continue
            data = os.urandom(size)
            path = f"/{B}/{mode}-{alg}-{sname}-{chunk}"
            name = f"{mode}/{alg}/{sname}/chunk{chunk}"
            try:
                r = put(path, mode, data, chunk, alg)
                g = get(path)
                res(name, r.status_code == 200 and g.status_code == 200 and g.content == data, f"put={r.status_code} {r.text[:200]} get={g.status_code} len={len(g.content)}/{size}")
            except Exception as e:  # noqa: BLE001
                res(name, False, f"{type(e).__name__}: {e}")

# negative cases: nothing may be stored, the status must be a client error, never a 5xx or a hang
neg = [("signed", "bad-chunk-sig", (400, 403)), ("signed-trailer", "bad-chunk-sig", (400, 403)), ("signed-trailer", "bad-trailer-sig", (400, 403)),
       ("signed-trailer", "bad-checksum", (400,)), ("unsigned-trailer", "bad-checksum", (400,)), ("signed", "truncate", (400, 403)),
       ("unsigned-trailer", "truncate", (400,)), ("signed-trailer", "truncate", (400, 403))]
for mode, tamper, codes in neg:
    path = f"/{B}/neg-{mode}-{tamper}"
    try:
        r = put(path, mode, os.urandom(200_000), 65536, "crc32c", tamper=tamper)
        res(f"negative/{mode}/{tamper}", r.status_code in codes, f"status={r.status_code} {r.text[:200]}")
        res(f"negative/{mode}/{tamper}/not-stored", get(path).status_code == 404, "object exists after failed PUT")
    except Exception as e:  # noqa: BLE001
        res(f"negative/{mode}/{tamper}", False, f"{type(e).__name__}: {e}")
r = put(f"/{B}/neg-declen", "signed", os.urandom(1000), 65536, decoded_len=5000)
res("negative/signed/decoded-length-mismatch", r.status_code == 400, f"{r.status_code} {r.text[:200]}")
r = put(f"/{B}/neg-declen2", "unsigned-trailer", os.urandom(1000), 65536, decoded_len=500)
res("negative/unsigned/decoded-length-mismatch", r.status_code == 400, f"{r.status_code} {r.text[:200]}")

# multipart over aws-chunked: CreateMultipartUpload via boto3-free raw call, UploadPart streaming, Complete
import re
now = datetime.datetime.now(datetime.timezone.utc).strftime("%Y%m%dT%H%M%SZ")
hdr = {"host": HOST, "x-amz-content-sha256": sha(b""), "x-amz-date": now}
sig, scope, signed = seed_signature("POST", f"/{B}/mpu", "uploads=", hdr, sha(b""), now)
hdr["authorization"] = f"AWS4-HMAC-SHA256 Credential={AK}/{scope}, SignedHeaders={signed}, Signature={sig}"
hdr.pop("host")
r = requests.post(f"{EP}/{B}/mpu?uploads=", headers=hdr)
m = re.search(r"<UploadId>([^<]+)</UploadId>", r.text)
if not m:
    res("mpu-create", False, r.text)
else:
    uid = m.group(1)
    parts, whole, etags = [], b"", []
    for pn, mode in ((1, "signed"), (2, "unsigned-trailer")):
        d = os.urandom(5 * 1024 * 1024 + pn)
        whole += d
        rr = put(f"/{B}/mpu", mode, d, 1024 * 1024, "crc32c", query=f"partNumber={pn}&uploadId={uid}")
        res(f"upload-part-{pn}-{mode}", rr.status_code == 200, f"{rr.status_code} {rr.text[:200]}")
        etags.append(rr.headers.get("ETag", ""))
    xml = "<CompleteMultipartUpload>" + "".join(f"<Part><PartNumber>{i + 1}</PartNumber><ETag>{e}</ETag></Part>" for i, e in enumerate(etags)) + "</CompleteMultipartUpload>"
    body = xml.encode()
    now = datetime.datetime.now(datetime.timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    hdr = {"host": HOST, "x-amz-content-sha256": sha(body), "x-amz-date": now}
    q = f"uploadId={uid}"
    sig, scope, signed = seed_signature("POST", f"/{B}/mpu", q, hdr, sha(body), now)
    hdr["authorization"] = f"AWS4-HMAC-SHA256 Credential={AK}/{scope}, SignedHeaders={signed}, Signature={sig}"
    hdr.pop("host")
    rc = requests.post(f"{EP}/{B}/mpu?{q}", headers=hdr, data=body)
    res("mpu-complete", rc.status_code == 200 and "<Error>" not in rc.text, f"{rc.status_code} {rc.text[:200]}")
    g = get(f"/{B}/mpu")
    res("mpu-roundtrip", g.content == whole, f"{g.status_code} {len(g.content)}/{len(whole)}")
print(f"SUMMARY pass={P} fail={F}")
sys.exit(1 if F else 0)
