"""Raw S3 XML probe (DOS-83 XML fidelity): configures a server through its S3 API with fixed documents, then records the raw
status / selected headers / body bytes of every config and response API.  Works against the Go reference and the Rust port.

  xml_probe.py <endpoint> <out.json> [setup|read]
    setup  create buckets / objects / configs, then read everything   (default)
    read   only read what an earlier `setup` left behind (cross-load test: Go started on Rust-written drives and back)
"""
import hashlib
import json
import sys
import urllib.parse

import requests
import urllib3
from botocore.auth import SigV4Auth
from botocore.awsrequest import AWSRequest
from botocore.credentials import Credentials

sys.path.insert(0, "/py")
from common import ROOT_AK, ROOT_SK, put_raw  # noqa

urllib3.disable_warnings()
ep = sys.argv[1]
out_path = sys.argv[2]
mode = sys.argv[3] if len(sys.argv) > 3 else "setup"
HDRS = {"content-type", "content-length", "etag", "x-amz-version-id", "x-amz-delete-marker", "x-amz-expiration", "x-amz-tagging-count",
        "x-amz-object-lock-mode", "x-amz-object-lock-legal-hold", "x-amz-server-side-encryption", "x-amz-bucket-region", "location", "content-encoding", "transfer-encoding"}
res = {}


def call(name, method, path, query="", body=b"", headers=None, anon=False, record=True):
    headers = dict(headers or {})
    url = ep + path + (("?" + query) if query else "")
    if body and "content-md5" not in headers and method in ("PUT", "POST") and query and "partNumber" not in query:
        headers["content-md5"] = __import__("base64").b64encode(hashlib.md5(body).digest()).decode()
    if not anon:
        headers["x-amz-content-sha256"] = hashlib.sha256(body).hexdigest()
        req = AWSRequest(method=method, url=url, data=body, headers=headers)
        SigV4Auth(Credentials(ROOT_AK, ROOT_SK), "s3", "us-east-1").add_auth(req)
        headers = dict(req.headers)
    r = requests.request(method, url, data=body, headers=headers, verify=False)
    if record:
        h = {k.lower(): v for k, v in r.headers.items() if k.lower() in HDRS or k.lower().startswith("x-amz-meta-")}
        res[name] = {"status": r.status_code, "headers": h, "body": r.content.decode("latin-1")}
    return r


def x(s):
    return s.encode()


NS = ' xmlns="http://s3.amazonaws.com/doc/2006-03-01/"'
LC = ("<LifecycleConfiguration><Rule><ID>expire-logs</ID><Status>Enabled</Status><Filter><Prefix>logs/&amp;&quot;</Prefix></Filter>"
      "<Expiration><Days>365</Days></Expiration><NoncurrentVersionExpiration><NoncurrentDays>30</NoncurrentDays></NoncurrentVersionExpiration></Rule>"
      "<Rule><ID>t</ID><Status>Disabled</Status><Filter><And><Prefix>p/</Prefix><Tag><Key>k</Key><Value>v</Value></Tag></And></Filter>"
      "<Expiration><ExpiredObjectDeleteMarker>true</ExpiredObjectDeleteMarker></Expiration></Rule></LifecycleConfiguration>")
SSE = ('<ServerSideEncryptionConfiguration' + NS + '><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>AES256</SSEAlgorithm>'
       '</ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>')
TAG = "<Tagging><TagSet><Tag><Key>k e/y</Key><Value>v+a=l</Value></Tag></TagSet></Tagging>"
POLICY = ('{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":{"AWS":["*"]},"Action":["s3:GetObject"],'
          '"Resource":["arn:aws:s3:::xp1/pub/*","arn:aws:s3:::xp1/a/*"]}]}')
CORS = ("<CORSConfiguration><CORSRule><AllowedOrigin>https://example.com</AllowedOrigin><AllowedMethod>GET</AllowedMethod>"
        "<AllowedHeader>*</AllowedHeader><MaxAgeSeconds>3000</MaxAgeSeconds></CORSRule></CORSConfiguration>")
VER = '<VersioningConfiguration' + NS + '><Status>Enabled</Status></VersioningConfiguration>'
VER_EXC = '<VersioningConfiguration><Status>Enabled</Status><ExcludedPrefixes><Prefix>tmp/</Prefix></ExcludedPrefixes></VersioningConfiguration>'
LOCK = ('<ObjectLockConfiguration' + NS + '><ObjectLockEnabled>Enabled</ObjectLockEnabled><Rule><DefaultRetention><Mode>GOVERNANCE</Mode>'
        '<Days>1</Days></DefaultRetention></Rule></ObjectLockConfiguration>')
NOTIF_EMPTY = "<NotificationConfiguration></NotificationConfiguration>"

KEYS = ["a/one.txt", "a/two.txt", "b&c \"d'e.txt", "top.txt", "tab\there.txt"]

if mode == "setup":
    for b in ["xp1", "xp2", "xplock"]:
        h = {"x-amz-bucket-object-lock-enabled": "true"} if b == "xplock" else {}
        call("make_" + b, "PUT", "/" + b, headers=h, record=False)
    for k in KEYS:
        call("put_" + k, "PUT", "/xp1/" + urllib.parse.quote(k, safe="/~"), body=b"hello " + k.encode(), headers={"x-amz-meta-foo": "bar<baz&"}, record=False)
    # config before anything is set
    call("pre_policy", "GET", "/xp2", "policy=")
    call("pre_lifecycle", "GET", "/xp2", "lifecycle=")
    call("pre_encryption", "GET", "/xp2", "encryption=")
    call("pre_tagging", "GET", "/xp2", "tagging=")
    call("pre_cors", "GET", "/xp2", "cors=")
    call("pre_replication", "GET", "/xp2", "replication=")
    call("pre_objectlock", "GET", "/xp2", "object-lock=")
    call("pre_versioning", "GET", "/xp2", "versioning=")
    call("pre_notification", "GET", "/xp2", "notification=")
    call("pre_location", "GET", "/xp2", "location=")
    call("pre_policystatus", "GET", "/xp2", "policyStatus=")
    # configs on xp1
    for nm, q, doc in [("lifecycle", "lifecycle=", LC), ("encryption", "encryption=", SSE), ("tagging", "tagging=", TAG), ("cors", "cors=", CORS),
                       ("policy", "policy=", POLICY), ("notification", "notification=", NOTIF_EMPTY), ("versioning", "versioning=", VER_EXC)]:
        call("put_cfg_" + nm, "PUT", "/xp1", q, body=x(doc))
    call("put_cfg_versioning2", "PUT", "/xp2", "versioning=", body=x(VER))
    call("put_cfg_lock", "PUT", "/xplock", "object-lock=", body=x(LOCK))
    call("put_cfg_notification2", "PUT", "/xp2", "notification=", body=x(NOTIF_EMPTY))
    # versions / delete markers / multipart
    call("ver_put1", "PUT", "/xp2/v.txt", body=b"one", record=False)
    call("ver_put2", "PUT", "/xp2/v.txt", body=b"two", record=False)
    call("ver_del", "DELETE", "/xp2/v.txt", record=True)
    call("ver_put3", "PUT", "/xp2/w.txt", body=b"w", record=False)
    r = call("mpu_init", "POST", "/xp2/mp.bin", "uploads=")
    uid = r.text.split("<UploadId>")[1].split("</UploadId>")[0]
    part = bytes(5 * 1024 * 1024)
    p1 = call("mpu_part1", "PUT", "/xp2/mp.bin", "partNumber=1&uploadId=" + uid, body=part, record=False)
    p2 = call("mpu_part2", "PUT", "/xp2/mp.bin", "partNumber=2&uploadId=" + uid, body=b"tail", record=False)
    call("mpu_list_parts", "GET", "/xp2/mp.bin", "uploadId=" + uid)
    call("mpu_list_uploads", "GET", "/xp2", "uploads=")
    cm = ("<CompleteMultipartUpload><Part><PartNumber>1</PartNumber><ETag>%s</ETag></Part><Part><PartNumber>2</PartNumber><ETag>%s</ETag></Part>"
          "</CompleteMultipartUpload>") % (p1.headers["ETag"], p2.headers["ETag"])
    call("mpu_complete", "POST", "/xp2/mp.bin", "uploadId=" + uid, body=x(cm))
    call("copy_object", "PUT", "/xp2/copy.txt", headers={"x-amz-copy-source": "/xp1/top.txt"})
    call("delete_multi", "POST", "/xp1", "delete=", body=x("<Delete><Object><Key>top.txt</Key></Object><Object><Key>nope</Key></Object></Delete>"),
         headers={"content-md5": __import__("base64").b64encode(hashlib.md5(b"<Delete><Object><Key>top.txt</Key></Object><Object><Key>nope</Key></Object></Delete>").digest()).decode()})
    call("obj_tag_put", "PUT", "/xp1/a/one.txt", "tagging=", body=x(TAG))
    call("obj_acl", "GET", "/xp1/a/one.txt", "acl=")
    call("bucket_acl", "GET", "/xp1", "acl=")
    # object lock: retention / legal hold
    call("lock_put", "PUT", "/xplock/lk.txt", body=b"locked", record=False)
    call("lock_ret_put", "PUT", "/xplock/lk.txt", "retention=", body=x('<Retention' + NS + '><Mode>GOVERNANCE</Mode><RetainUntilDate>2099-01-02T03:04:05.000Z</RetainUntilDate></Retention>'))
    call("lock_hold_put", "PUT", "/xplock/lk.txt", "legal-hold=", body=x('<LegalHold' + NS + '><Status>ON</Status></LegalHold>'))
    # non-UTF-8 user metadata (needs a hand signed request)
    rr = put_raw(ep, "xp1", "binmeta.txt", b"bin", {"x-amz-meta-bin": b"\xff\xfe\xe9\x80ab", "x-amz-meta-utf": "héllo".encode()})
    res["put_binmeta"] = {"status": rr.status_code, "headers": {}, "body": rr.content.decode("latin-1")}

# ---- reads ----
for nm, b, q in [("location", "xp1", "location="), ("versioning", "xp1", "versioning="), ("versioning2", "xp2", "versioning="), ("notification", "xp1", "notification="),
                 ("lifecycle", "xp1", "lifecycle="), ("encryption", "xp1", "encryption="), ("tagging", "xp1", "tagging="), ("cors", "xp1", "cors="),
                 ("policy", "xp1", "policy="), ("policystatus", "xp1", "policyStatus="), ("objectlock", "xplock", "object-lock="),
                 ("acl", "xp1", "acl="), ("list_v1", "xp1", ""), ("list_v1_delim", "xp1", "delimiter=%2F&max-keys=2"), ("list_v2", "xp1", "list-type=2"),
                 ("list_v2_delim", "xp1", "list-type=2&delimiter=%2F&prefix=a%2F"), ("list_v2_meta", "xp1", "list-type=2&metadata=true"),
                 ("list_v1_enc", "xp1", "encoding-type=url"), ("list_versions", "xp2", "versions="), ("list_versions_enc", "xp1", "versions=&encoding-type=url&max-keys=3"),
                 ("list_uploads2", "xp2", "uploads="), ("list_empty", "xp3", "")]:
    call("get_" + nm, "GET", "/" + b, q)
call("get_list_buckets", "GET", "/")
call("get_obj_tags", "GET", "/xp1/a/one.txt", "tagging=")
call("get_obj_acl", "GET", "/xp1/a/one.txt", "acl=")
call("get_lock_ret", "GET", "/xplock/lk.txt", "retention=")
call("get_lock_hold", "GET", "/xplock/lk.txt", "legal-hold=")
call("head_obj", "HEAD", "/xp1/a/one.txt")
call("head_binmeta", "HEAD", "/xp1/binmeta.txt")
call("get_binmeta", "GET", "/xp1/binmeta.txt")
call("err_nosuchkey", "GET", "/xp1/nokey")
call("err_nosuchbucket", "GET", "/nobucket/x")
call("err_nosuchbucket_list", "GET", "/nobucket")
call("err_anon_denied", "GET", "/xp1/binmeta.txt", anon=True)
call("err_bad_sig", "GET", "/xp1", anon=True, headers={"x-amz-date": __import__("datetime").datetime.now(__import__("datetime").timezone.utc).strftime("%Y%m%dT%H%M%SZ"), "x-amz-content-sha256": "UNSIGNED-PAYLOAD", "authorization": "AWS4-HMAC-SHA256 Credential=oracleroot/%s/us-east-1/s3/aws4_request, SignedHeaders=host;x-amz-content-sha256;x-amz-date, Signature=0000000000000000000000000000000000000000000000000000000000000000" % __import__("datetime").datetime.now(__import__("datetime").timezone.utc).strftime("%Y%m%d")})
call("err_malformed", "PUT", "/xp1", "versioning=", body=b"<oops")
call("err_invalid_range", "GET", "/xp1/a/one.txt", headers={"range": "bytes=9999-"})
call("err_bucket_exists", "PUT", "/xp1")
call("err_no_lc", "GET", "/xp2", "lifecycle=")
call("err_delete_nonempty", "DELETE", "/xp1")

json.dump(res, open(out_path, "w"), indent=1, sort_keys=True)
print("probe done:", len(res), "responses ->", out_path)
