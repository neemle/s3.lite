"""TEMPORARY (DOS-304): a drive misses the retry of a part and is back before the completion (4 drives).

The upload directory of one drive is moved away while part 1 is uploaded again, then moved back, so that drive still holds
the first shard. The completed object is read by the server that wrote it and by the other one. A writer whose label starts
with "note:" is only reported, the others must pass. The container is thrown away after the run, so nothing is removed."""
import glob
import hashlib
import os
import sys

import s3util
from s3util import MIB, ssec
from server import Kind, Server, make_certs, ours_env, scan_log, stop_leftovers

BUCKET = "missed"
CASES = {  # name -> (arguments of the create call, of every part and read call, whether the retry sends other content)
    "plain": ({}, {}, True),
    "s3": ({"ServerSideEncryption": "AES256"}, {}, False),
    "kms": ({"ServerSideEncryption": "aws:kms", "SSEKMSKeyId": "bed-key"}, {}, False),
    "ssec": (ssec(), ssec(), False),
    "plain-single": ({}, {}, True),  # one part only: the stale drive is left with an empty data directory
}
failures = []


def data(label, size):
    return hashlib.shake_256(label.encode()).digest(size)


def report(writer, what, ok, detail):
    hard = not writer.startswith("note:")
    print("    %s %s %s" % ("PASS" if ok else ("FAIL" if hard else "NOTE"), what, detail), flush=True)
    if hard and not ok:
        failures.append("%s %s" % (what, detail))


def upload(c, case, drives, missing):
    """one object of two parts whose part 1 is uploaded again while drive `missing` does not see the upload"""
    create, extra, other = CASES[case]
    key = "%s-%d" % (case, missing)
    uid = c.create_multipart_upload(Bucket=BUCKET, Key=key, **create)["UploadId"]
    multipart = os.path.join(drives[missing], ".minio.sys", "multipart", "*", "*")
    held = glob.glob(multipart)
    assert len(held) == 1, held
    args = dict(Bucket=BUCKET, Key=key, UploadId=uid, **extra)
    first = data(key + "/one", 5 * MIB + 100)
    c.upload_part(PartNumber=1, Body=first, **args)
    tail = data(key + "/tail", 300 * 1024 + 7)
    two = None if case.endswith("-single") else c.upload_part(PartNumber=2, Body=tail, **args)["ETag"]
    aside = drives[missing] + "-aside-" + key
    os.rename(held[0], aside)
    again = data(key + "/two", len(first)) if other else first
    one = c.upload_part(PartNumber=1, Body=again, **args)["ETag"]
    if os.path.exists(held[0]):
        os.rename(held[0], aside + "-made-meanwhile")
    os.rename(aside, held[0])
    parts = [{"PartNumber": 1, "ETag": one}] + ([{"PartNumber": 2, "ETag": two}] if two else [])
    c.complete_multipart_upload(Bucket=BUCKET, Key=key, UploadId=uid, MultipartUpload={"Parts": parts})
    return key, extra, again + (tail if two else b"")


def read(c, writer, reader, key, extra, want):
    for attempt in (1, 2):
        try:
            got = c.get_object(Bucket=BUCKET, Key=key, **extra)["Body"].read()
            ok, detail = got == want, "%d bytes, %s" % (len(got), "equal" if got == want else "OTHER BYTES")
        except Exception as e:  # noqa: BLE001
            ok, detail = False, s3util.error_of(e)
        report(writer, "%s wrote, %s reads %s #%d" % (writer, reader, key, attempt), ok, detail)


def run(label, first, second):
    print("=== missed retry, %s writes" % label, flush=True)
    name = label.replace(":", "-")
    drives = ["/drives/missed-%s/d%d" % (name, i) for i in range(1, 5)]
    for d in drives:
        os.makedirs(d)

    def turn(kind, step):
        log = "/out/reupload/missed-%s-%s.log" % (name, step)
        server = Server(kind, drives, log).wait_ready()
        return server, s3util.client(server.endpoint), log

    def done(server, log):
        server.stop()
        report(label, "no panic in %s" % os.path.basename(log), scan_log(log)[0] == 0, "")

    server, c, log = turn(first, "1")
    c.create_bucket(Bucket=BUCKET)
    written = []
    for case in CASES:
        for missing in range(4):
            try:
                made = upload(c, case, drives, missing)
                read(c, label, first.name, *made)
                written.append(made)
            except Exception as e:  # noqa: BLE001
                report(label, "%s: %s with drive %d away" % (label, case, missing + 1), False, repr(e)[:400])
    done(server, log)

    server, c, log = turn(second, "2")
    for made in written:
        read(c, label, second.name, *made)
    done(server, log)


def main():
    make_certs()
    ours = Kind("ours", os.environ["OURS_BIN"], ours_env(), "rest")
    original = Kind("original", os.environ["ORIGINAL_BIN"], {}, "client")
    before = Kind("ours", os.environ["BEFORE_BIN"], ours_env(), "rest")
    for label, first, second in (("fixed", ours, original), ("note:before-fix", before, original), ("note:original", original, ours)):
        try:
            run(label, first, second)
        except Exception as e:  # noqa: BLE001
            report(label, "%s: run completes" % label, False, repr(e)[:600])
        finally:
            stop_leftovers()
    print("RESULT: %d failures" % len(failures))
    for f in failures:
        print("  " + f)
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
