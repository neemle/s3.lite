"""Wave 2 restart persistence (kill -9 in the middle of PUTs). Args (run in order by run.sh):
prepare   IAM user/policy/group/svcacct, config change, bucket metadata (versioning, tags, policy, lifecycle, notification), baseline
          objects + manifest, an open multipart upload with two uploaded parts
hammer    N threads PUT 8 MiB objects in a loop; the intended sha256 is written to /state/<key>.sha BEFORE the PUT and /state/<key>.done
          after a 200; also uploads parts of a second open multipart upload. It never ends by itself (run.sh kills the server, then
          this container with docker kill / waits for the connection errors)
verify    after the restart: baseline intact, every hammered key is either absent or complete and equal to its intended sha (and when
          .done exists it MUST be present), the open uploads are listed or cleanly gone, listing == HEAD-able keys, IAM and config and
          bucket metadata survived, writes work again"""
import hashlib, json, os, sys, threading, time
from w2lib import *  # noqa: F401,F403

s3 = s3client()
B = "rsb"
ST = "/state"


@case
def prepare():
    os.makedirs(ST, exist_ok=True)
    s3.create_bucket(Bucket=B)
    s3.put_bucket_versioning(Bucket=B, VersioningConfiguration={"Status": "Enabled"})
    s3.put_bucket_tagging(Bucket=B, Tagging={"TagSet": [{"Key": "persist", "Value": "yes"}]})
    s3.put_bucket_lifecycle_configuration(Bucket=B, LifecycleConfiguration={"Rules": [
        {"ID": "keep", "Status": "Enabled", "Filter": {"Prefix": "tmp/"}, "Expiration": {"Days": 30}}]})
    pol = json.dumps({"Version": "2012-10-17", "Statement": [{"Effect": "Allow", "Principal": {"AWS": ["*"]}, "Action": ["s3:GetObject"],
                                                              "Resource": [f"arn:aws:s3:::{B}/public/*"]}]})
    s3.put_bucket_policy(Bucket=B, Policy=pol)
    man = {}
    for i in range(10):
        d = os.urandom(1000 * (i + 1) * 37)
        s3.put_object(Bucket=B, Key=f"base/{i}", Body=d)
        man[f"base/{i}"] = sha(d)
    json.dump(man, open(f"{ST}/manifest.json", "w"))
    s3.put_object(Bucket=B, Key="public/p", Body=b"pub")
    mc_alias("w2")
    mc("admin", "user", "add", "w2", "persistu", "persistu-secret1")
    open("/tmp/pp.json", "w").write(json.dumps({"Version": "2012-10-17", "Statement": [{"Effect": "Allow", "Action": ["s3:GetObject"], "Resource": [f"arn:aws:s3:::{B}/*"]}]}))
    res("restart-iam-create", mc("admin", "policy", "create", "w2", "persistpol", "/tmp/pp.json")[0] == 0)
    mc("admin", "policy", "attach", "w2", "persistpol", "--user", "persistu")
    mc("admin", "group", "add", "w2", "persistg", "persistu")
    mc("admin", "user", "svcacct", "add", "w2", "persistu", "--access-key", "persistsvc1", "--secret-key", "persistsvc-secret1")
    rc, out = mc("admin", "config", "set", "w2", "api", "stale_uploads_expiry=36h")
    res("restart-config-set", rc == 0, out)
    u = s3.create_multipart_upload(Bucket=B, Key="open-upload")["UploadId"]
    parts = []
    for i in (1, 2):
        p = os.urandom(5 * 1024 * 1024)
        parts.append({"PartNumber": i, "ETag": s3.upload_part(Bucket=B, Key="open-upload", UploadId=u, PartNumber=i, Body=p)["ETag"], "sha": sha(p)})
    json.dump({"uid": u, "parts": parts}, open(f"{ST}/open.json", "w"))
    res("restart-prepared", True)


@case
def hammer():
    stop = False
    n = [0]

    def worker(w):
        i = 0
        while True:
            key = f"hammer/{w}-{i}"
            d = os.urandom(8 * 1024 * 1024)
            open(f"{ST}/{key.replace('/', '_')}.sha", "w").write(sha(d))
            try:
                s3.put_object(Bucket=B, Key=key, Body=d)
                open(f"{ST}/{key.replace('/', '_')}.done", "w").write("1")
                n[0] += 1
            except Exception:  # noqa: BLE001
                return
            i += 1
    ts = [threading.Thread(target=worker, args=(w,), daemon=True) for w in range(6)]
    [t.start() for t in ts]
    print("hammer running", flush=True)
    [t.join() for t in ts]
    print("hammer ended after", n[0], "completed PUTs", flush=True)


@case
def verify():
    man = json.load(open(f"{ST}/manifest.json"))
    names = os.listdir(ST)
    keys = sorted(f[:-4] for f in names if f.endswith(".sha"))
    done = {f[:-5] for f in names if f.endswith(".done")}
    res("hammer-had-inflight-and-done-keys", len(keys) > 0, len(keys))
    print(f"   hammer keys {len(keys)}, acknowledged {len(done)}")
    bad, absent_ack, partial = [], [], []
    for k in keys:
        key = k.replace("hammer_", "hammer/", 1)
        want = open(f"{ST}/{k}.sha").read()
        try:
            got = s3.get_object(Bucket=B, Key=key)["Body"].read()
        except Exception as e:  # noqa: BLE001
            if code_of(e)[0] in ("NoSuchKey",) or code_of(e)[1] == 404:
                if k in done:
                    absent_ack.append(key)
                continue
            bad.append((key, str(e)[:80]))
            continue
        if sha(got) != want:
            partial.append((key, len(got)))
    res("restart-acknowledged-puts-survive", not absent_ack, absent_ack[:5])
    res("restart-no-corrupt-or-partial-object", not partial, partial[:5])
    res("restart-no-unexpected-get-errors", not bad, bad[:5])
    listed = [o["Key"] for pg in s3.get_paginator("list_objects_v2").paginate(Bucket=B, Prefix="hammer/") for o in pg.get("Contents", [])]
    head_bad = [k for k in listed if fails(lambda: s3.head_object(Bucket=B, Key=k))[0]]
    res("restart-listing-matches-head", not head_bad, head_bad[:5])
    print(f"   listed {len(listed)} hammer keys after the crash")
    for k, want in man.items():
        got = s3.get_object(Bucket=B, Key=k)["Body"].read()
        if sha(got) != want:
            res("restart-baseline-intact", False, k)
            break
    else:
        res("restart-baseline-intact", True)
    # open multipart upload still usable
    op = json.load(open(f"{ST}/open.json"))
    ups = [u["UploadId"] for u in s3.list_multipart_uploads(Bucket=B).get("Uploads", [])]
    done_already = not fails(lambda: s3.head_object(Bucket=B, Key="open-upload"))[0]   # a second verify after the first completed it
    if not done_already:
        # the listing reads the drives, not the memory of the process that started the upload
        res("restart-open-upload-listed", op["uid"] in ups, ups)
        for pre in ("open-upload", "open-up", "open-"):
            by_prefix = [u["UploadId"] for u in s3.list_multipart_uploads(Bucket=B, Prefix=pre).get("Uploads", [])]
            res(f"restart-open-upload-listed-by-prefix-{pre}", op["uid"] in by_prefix, by_prefix)
        res("restart-open-upload-not-listed-by-other-prefix", not s3.list_multipart_uploads(Bucket=B, Prefix="zzz").get("Uploads"))
        ps = s3.list_parts(Bucket=B, Key="open-upload", UploadId=op["uid"])["Parts"]
        res("restart-open-upload-parts-intact", [p["PartNumber"] for p in ps] == [1, 2], ps)
        s3.complete_multipart_upload(Bucket=B, Key="open-upload", UploadId=op["uid"], MultipartUpload={
            "Parts": [{"PartNumber": p["PartNumber"], "ETag": p["ETag"]} for p in ps]})
        data = s3.get_object(Bucket=B, Key="open-upload")["Body"].read()
        res("restart-open-upload-completes", hashlib.sha256(data[:5 * 1024 * 1024]).hexdigest() == op["parts"][0]["sha"]
            and hashlib.sha256(data[5 * 1024 * 1024:]).hexdigest() == op["parts"][1]["sha"], len(data))
    # metadata and IAM survived
    res("restart-bucket-versioning", s3.get_bucket_versioning(Bucket=B).get("Status") == "Enabled")
    res("restart-bucket-tags", s3.get_bucket_tagging(Bucket=B)["TagSet"][0]["Key"] == "persist")
    res("restart-bucket-lifecycle", s3.get_bucket_lifecycle_configuration(Bucket=B)["Rules"][0]["ID"] == "keep")
    res("restart-bucket-policy", "public/*" in s3.get_bucket_policy(Bucket=B)["Policy"])
    import requests
    res("restart-anonymous-policy-read", requests.get(f"{EP}/{B}/public/p", timeout=20).content == b"pub")
    mc_alias("w2")
    rc, out = mc("admin", "user", "ls", "w2")
    res("restart-user-persisted", rc == 0 and "persistu" in out, out)
    rc, out = mc("admin", "policy", "ls", "w2")
    res("restart-policy-persisted", "persistpol" in out, out)
    rc, out = mc("admin", "group", "info", "w2", "persistg")
    res("restart-group-persisted", rc == 0 and "persistu" in out, out)
    rc, out = mc("admin", "user", "svcacct", "ls", "w2", "persistu")
    res("restart-svcacct-persisted", rc == 0 and "persistsvc1" in out, out)
    rc, out = mc("admin", "config", "get", "w2", "api")
    res("restart-config-persisted", "stale_uploads_expiry=36h" in out, out)
    u = s3client(ak="persistu", sk="persistu-secret1")
    res("restart-user-can-read-by-policy", u.get_object(Bucket=B, Key="public/p")["Body"].read() == b"pub")
    sv = s3client(ak="persistsvc1", sk="persistsvc-secret1")
    res("restart-svcacct-works", sv.get_object(Bucket=B, Key="public/p")["Body"].read() == b"pub")
    # prometheus with the default (jwt) auth: anonymous refused, the generated bearer token accepted
    r = requests.get(f"{EP}/minio/v2/metrics/cluster", timeout=20)
    res("metrics-jwt-anonymous-refused", r.status_code in (401, 403), r.status_code)
    rc, out = mc("admin", "prometheus", "generate", "w2", "cluster")
    tok = next((l.split(":", 1)[1].strip() for l in out.splitlines() if "bearer_token" in l), "")
    res("metrics-jwt-token-generated", rc == 0 and len(tok) > 20, out[:200])
    for path in ("/minio/v2/metrics/cluster", "/minio/metrics/v3"):
        r = requests.get(EP + path, headers={"Authorization": "Bearer " + tok}, timeout=20)
        res(f"metrics-jwt-{path.rsplit('/', 1)[-1]}-with-token", r.status_code == 200 and "minio_" in r.text, f"{r.status_code} {r.text[:100]}")
    r = requests.get(f"{EP}/minio/v2/metrics/cluster", headers={"Authorization": "Bearer " + tok[:-3] + "xyz"}, timeout=20)
    res("metrics-jwt-tampered-token-refused", r.status_code in (401, 403), r.status_code)
    d = os.urandom(3_000_000)
    s3.put_object(Bucket=B, Key="after-restart", Body=d)
    res("restart-new-write-ok", sha(s3.get_object(Bucket=B, Key="after-restart")["Body"].read()) == sha(d))


finish()
