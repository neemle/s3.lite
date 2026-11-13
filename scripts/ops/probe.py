"""Black-box probe of a running Silo/MinIO-compatible server (DOS-83 operational parity).
usage: probe.py <base-url> [--console <url>]   prints a normalised, diff-able report (no timestamps/ids)."""
import re, sys, time, urllib3, requests
urllib3.disable_warnings()

base = sys.argv[1]
console = sys.argv[sys.argv.index("--console") + 1] if "--console" in sys.argv else None
SKIP = {"date", "accept-ranges"}  # volatile / irrelevant
ID = re.compile(r"[0-9A-F]{16}")


def norm(k, v):
    k = k.lower()
    if k == "x-amz-request-id" or k == "x-amz-id-2":
        return "<id>" if v else "<empty>"
    if k == "x-minio-deployment-id":
        return "<uuid>" if re.fullmatch(r"[0-9a-f-]{36}", v) else v
    if k == "etag" or k == "last-modified":
        return "<v>"
    return v


def show(method, url, **kw):
    try:
        r = requests.request(method, url, verify=False, timeout=10, allow_redirects=False, **kw)
    except Exception as e:
        print(f"{method} {url.replace(base, '')} -> EXC {type(e).__name__}")
        return None
    path = url.replace(base, "").replace(console or "\0", "<console>")
    print(f"{method} {path} -> {r.status_code}")
    for k in sorted(r.headers, key=str.lower):
        if k.lower() in SKIP:
            continue
        print(f"    {k.lower()}: {norm(k, r.headers[k])}")
    body = r.content[:200]
    if r.status_code >= 400 and body:
        print("    body:", re.sub(r"<RequestId>[^<]*</RequestId>|<HostId>[^<]*</HostId>", "", body.decode("latin1")))
    return r


for _ in range(120):
    try:
        if requests.get(base + "/minio/health/ready", verify=False, timeout=2).status_code == 200:
            break
    except Exception:
        pass
    time.sleep(1)

for p in ["/minio/health/live", "/minio/health/ready", "/minio/health/cluster", "/minio/health/cluster/read",
          "/minio/health/cluster?maintenance=true", "/minio/health/nonexistent"]:
    show("GET", base + p)
    show("HEAD", base + p)
show("GET", base + "/")                      # anonymous service-level request: AccessDenied + common headers
show("GET", base + "/no-such-bucket/")       # anonymous bucket request
show("OPTIONS", base + "/", headers={"Origin": "http://example.com", "Access-Control-Request-Method": "GET"})
if console:
    show("GET", console + "/")
    show("GET", console + "/api/v1/login")
    show("GET", console + "/minio/health/live")
