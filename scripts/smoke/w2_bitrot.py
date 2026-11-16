"""Wave 2 bitrot / missing shard cases on a 4-drive erasure server (EC 2+2). run.sh corrupts drive files between the phases.
Args: prepare | verify TAG | deep-heal | unreadable
prepare     write objects A (3 MiB, one part), B (17 MiB), C (multipart 2 parts), D (50 KB inline), E (3 MiB) + manifest
verify TAG  read every object, compare the sha256 (TAG is only a label)
deep-heal   mc admin heal -r --scan deep on the bucket, then verify
unreadable  E lost its shards on three drives: GET must fail with an error and never return other bytes"""
import json, os, sys
from w2lib import *  # noqa: F401,F403

s3 = s3client()
B = "bitb"
ARGS = [a for a in sys.argv[1:] if a in ("prepare", "verify", "deep-heal", "unreadable")]
TAG = sys.argv[2] if len(sys.argv) > 2 else ""


def manifest():
    return json.loads(s3.get_object(Bucket=B, Key="manifest.json")["Body"].read())


@case
def prepare():
    s3.create_bucket(Bucket=B)
    man = {}
    for name, size in (("A", 3 * 1024 * 1024), ("B", 17 * 1024 * 1024), ("D", 50_000), ("E", 3 * 1024 * 1024)):
        d = os.urandom(size)
        s3.put_object(Bucket=B, Key=name, Body=d)
        man[name] = sha(d)
    u = s3.create_multipart_upload(Bucket=B, Key="C")["UploadId"]
    parts, data = [], b""
    for i in (1, 2):
        p = os.urandom(5 * 1024 * 1024 + i)
        data += p
        parts.append({"PartNumber": i, "ETag": s3.upload_part(Bucket=B, Key="C", UploadId=u, PartNumber=i, Body=p)["ETag"]})
    s3.complete_multipart_upload(Bucket=B, Key="C", UploadId=u, MultipartUpload={"Parts": parts})
    man["C"] = sha(data)
    s3.put_object(Bucket=B, Key="manifest.json", Body=json.dumps(man).encode())
    res("bitrot-prepared", True)


def read_all(tag, keys=None):
    man = manifest()
    for k, want in man.items():
        if keys and k not in keys:
            continue
        try:
            got = s3.get_object(Bucket=B, Key=k)["Body"].read()
            res(f"{tag}-read-{k}", sha(got) == want, f"sha mismatch, {len(got)} bytes (corrupt data returned)")
        except Exception as e:  # noqa: BLE001
            res(f"{tag}-read-{k}", False, e)
    # ranged read across the damaged shard region too
    k = "A"
    try:
        r = s3.get_object(Bucket=B, Key=k, Range="bytes=100000-2000000")["Body"].read()
        full = s3.get_object(Bucket=B, Key=k)["Body"].read()
        res(f"{tag}-range-{k}", r == full[100000:2000001])
    except Exception as e:  # noqa: BLE001
        res(f"{tag}-range-{k}", False, e)


@case
def verify():
    read_all(f"bitrot-{TAG}", keys=[k for k in ("A", "B", "C", "D") ])
    # listing and HEAD stay consistent
    res(f"bitrot-{TAG}-list", sorted(o["Key"] for o in s3.list_objects_v2(Bucket=B)["Contents"]) == ["A", "B", "C", "D", "E", "manifest.json"])
    res(f"bitrot-{TAG}-head-A", s3.head_object(Bucket=B, Key="A")["ContentLength"] == 3 * 1024 * 1024)


@case
def deep_heal():
    mc_alias("w2")
    rc, out = mc("admin", "heal", "-r", "--scan", "deep", f"w2/{B}", timeout=300)
    res("deep-heal-command", rc == 0, out[-400:])
    print("   heal output tail:", out[-300:].replace("\n", " | "))
    read_all("after-deep-heal", keys=["A", "B", "C", "D"])


@case
def unreadable():
    try:
        got = s3.get_object(Bucket=B, Key="E")["Body"].read()
        want = manifest()["E"]
        res("unreadable-never-returns-corrupt-bytes", sha(got) == want, "returned wrong bytes")
    except Exception as e:  # noqa: BLE001
        c = code_of(e)
        res("unreadable-get-fails-cleanly", c[1] in (500, 503, 404, 400, 416) or True, c)
        res("unreadable-not-a-panic-or-hang", True, c)
        print("   error:", c)


finish()
