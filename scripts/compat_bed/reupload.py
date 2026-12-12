"""TEMPORARY (DOS-304): encrypted multipart objects whose parts were uploaded twice, read by the other server.

For each drive layout and each server as the writer: the writer makes whole objects (part 1 uploaded twice, part 2 uploaded
and then replaced by a part copy) and leaves uploads open with part 1 uploaded twice; the other server reads the objects,
finishes the open uploads and reads them; the writer reads those. Every read is compared with the bytes that were sent."""
import hashlib
import os
import shutil
import sys

import s3util
from s3util import MIB, ssec, text
from server import Kind, Server, make_certs, ours_env, scan_log

BUCKET = "reup"
CASES = {  # name -> (arguments of the create call, arguments of every part and read call)
    "s3": ({"ServerSideEncryption": "AES256"}, {}),
    "kms": ({"ServerSideEncryption": "aws:kms", "SSEKMSKeyId": "bed-key"}, {}),
    "ssec": (ssec(), ssec()),
    "s3-compressed.txt": ({"ServerSideEncryption": "AES256"}, {}),
}
SIZES = (5 * MIB + 100, 300 * 1024 + 7)
failures = []


def data(case, label, size):
    """content of one upload of one part, different for every label"""
    if case.endswith(".txt"):
        return text(size, int.from_bytes(hashlib.sha256(label.encode()).digest()[:3], "big"))
    return hashlib.shake_256(("%s/%s" % (case, label)).encode()).digest(size)


def check(what, ok, detail=""):
    print("    %s %s %s" % ("PASS" if ok else "FAIL", what, detail), flush=True)
    if not ok:
        failures.append("%s %s" % (what, detail))


def stream_random(drive):
    """the DARE random value of part 1 of the only open upload, read off the single drive (32 bytes of bitrot hash first)"""
    found = [os.path.join(d, f) for d, _, files in os.walk(os.path.join(drive, ".minio.sys", "multipart")) for f in files if f == "part.1"]
    assert len(found) == 1, found
    header = open(found[0], "rb").read(48)[32:]
    assert header[0] == 0x20 and header[1] in (0, 1), header.hex()
    return bytes([header[4] & 0x7f]) + header[5:16]


class Upload:
    def __init__(self, c, case, key):
        self.case, self.key = case, key
        self.create, self.part = CASES[case]
        self.id = c.create_multipart_upload(Bucket=BUCKET, Key=key, **self.create)["UploadId"]
        self.parts, self.content = {}, {}

    def put(self, c, number, label):
        body = data(self.case, "%s/%s" % (self.key, label), SIZES[number - 1])
        r = c.upload_part(Bucket=BUCKET, Key=self.key, UploadId=self.id, PartNumber=number, Body=body, **self.part)
        self.parts[number], self.content[number] = r["ETag"], body

    def copy(self, c, number, label):
        body = data(self.case, "%s/%s" % (self.key, label), SIZES[number - 1])
        source = "source-%s-%d" % (self.case, number)
        c.put_object(Bucket=BUCKET, Key=source, Body=body)
        r = c.upload_part_copy(Bucket=BUCKET, Key=self.key, UploadId=self.id, PartNumber=number,
                               CopySource={"Bucket": BUCKET, "Key": source}, **self.part)
        self.parts[number], self.content[number] = r["CopyPartResult"]["ETag"], body

    def first_part_twice(self, c, drive, writer):
        self.put(c, 1, "one")
        before = stream_random(drive) if drive else None
        self.put(c, 1, "two")
        if drive:
            after = stream_random(drive)
            what = "%s %s: nonce of part 1, first %s second %s" % (writer, self.key, before.hex(), after.hex())
            if writer == "ours":
                check(what, before != after)
            else:
                print("    NOTE %s -> %s" % (what, "DIFFERENT" if before != after else "SAME"), flush=True)

    def finish(self, c):
        self.put(c, 2, "three")
        self.copy(c, 2, "four")
        parts = [{"PartNumber": n, "ETag": self.parts[n]} for n in sorted(self.parts)]
        c.complete_multipart_upload(Bucket=BUCKET, Key=self.key, UploadId=self.id, MultipartUpload={"Parts": parts})

    def read(self, c, reader):
        want = b"".join(self.content[n] for n in sorted(self.content))
        cut = SIZES[0]
        for rng, expected in ((None, want), ((cut - 70000, cut + 70000), want[cut - 70000:cut + 70001])):
            kw = dict(self.part)
            if rng:
                kw["Range"] = "bytes=%d-%d" % rng
            try:
                got = c.get_object(Bucket=BUCKET, Key=self.key, **kw)["Body"].read()
                ok, detail = got == expected, "%d bytes sha256 %s" % (len(got), hashlib.sha256(got).hexdigest()[:16])
            except Exception as e:  # noqa: BLE001
                ok, detail = False, s3util.error_of(e)
            check("%s reads %s%s" % (reader, self.key, " range" if rng else ""), ok, detail)


def run(layout, count, first, second):
    print("=== %s, %s writes first" % (layout, first.name), flush=True)
    root = "/drives/reup-%s-%s" % (layout, first.name)
    shutil.rmtree(root, ignore_errors=True)
    drives = ["%s/d%d" % (root, i) for i in range(1, count + 1)]
    for d in drives:
        os.makedirs(d)

    def turn(kind, label):
        log = "/out/reupload/%s-%s-%s.log" % (layout, first.name, label)
        server = Server(kind, drives, log).wait_ready()
        return server, s3util.client(server.endpoint), log

    def done(server, log):
        server.stop()
        check("no panic in %s" % os.path.basename(log), scan_log(log)[0] == 0)

    server, c, log = turn(first, "1")
    c.create_bucket(Bucket=BUCKET)
    whole, open_ = [], []
    for case in CASES:
        up = Upload(c, case, "whole-" + case)
        drive = drives[0] if count == 1 and not case.endswith(".txt") else None
        up.first_part_twice(c, drive, first.name)
        up.finish(c)
        up.read(c, first.name)
        whole.append(up)
    for case in CASES:
        up = Upload(c, case, "open-" + case)
        up.first_part_twice(c, None, first.name)
        open_.append(up)
    done(server, log)

    server, c, log = turn(second, "2")
    for up in whole:
        up.read(c, second.name)
    for up in open_:
        up.put(c, 1, "handed-over")
        up.finish(c)
        up.read(c, second.name)
    done(server, log)

    server, c, log = turn(first, "3")
    for up in open_:
        up.read(c, first.name)
    done(server, log)


def main():
    make_certs()
    ours = Kind("ours", os.environ["OURS_BIN"], ours_env(), "rest")
    original = Kind("original", os.environ["ORIGINAL_BIN"], {}, "client")
    for layout, count in (("single", 1), ("erasure", 4)):
        for first, second in ((ours, original), (original, ours)):
            try:
                run(layout, count, first, second)
            except Exception as e:  # noqa: BLE001
                check("%s, %s writes first: run completes" % (layout, first.name), False, repr(e)[:600])
            finally:
                from server import stop_leftovers
                stop_leftovers()
    print("RESULT: %d failures" % len(failures))
    for f in failures:
        print("  " + f)
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
