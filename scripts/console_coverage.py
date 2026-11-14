"""Console REST coverage (DOS-83): calls every operation of web/swagger.yml once against the Rust console and fails
when one answers 501 (not implemented) or a router 404/405 (the route table says the operation exists).

usage: console_coverage.py <rust-console-url> [swagger.yml]
Needs a server with the root credentials minioadmin / s3liteadmin123."""
import re, sys
import requests

base = sys.argv[1].rstrip("/")
swagger = sys.argv[2] if len(sys.argv) > 2 else "/swagger.yml"
ops, path, inpaths = [], None, False
for line in open(swagger, encoding="utf8"):
    if line.startswith("paths:"):
        inpaths = True
        continue
    if inpaths and re.match(r"^\S", line):
        break
    m = re.match(r"^  (/\S*?):\s*$", line)
    if m and inpaths:
        path = m.group(1)
        continue
    m = re.match(r"^    (get|post|put|delete|patch):", line)
    if m and inpaths:
        ops.append((m.group(1).upper(), path))

s = requests.Session()
r = s.post(base + "/api/v1/login", json={"accessKey": "minioadmin", "secretKey": "s3liteadmin123"})
assert r.status_code == 204, r.text
missing = []
for method, p in ops:
    url = re.sub(r"\{[^}]*\}", "x", p)
    if method == "POST" and p == "/logout":
        continue  # would end the session
    if p == "/service/restart":
        continue  # would restart the server
    r = s.request(method, base + "/api/v1" + url, json={}, timeout=60)
    bad = r.status_code == 501 or (r.status_code in (404, 405) and r.headers.get("content-type", "").startswith("application/json")
                                   and '"code":' in r.text.replace(" ", ""))
    print(("MISSING " if bad else "ok      ") + method + " " + p + " -> " + str(r.status_code))
    if bad:
        missing.append((method, p))
print("operations: %d, missing: %d" % (len(ops), len(missing)))
sys.exit(1 if missing else 0)
