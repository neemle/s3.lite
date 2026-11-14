"""Second step of the legacy volume: format.json of every drive gets the CRCMOD distribution algorithm of releases before 2020-06.

The objects are converted to the xl.json layout before by the real-Go scratch test zz_oracle_legacy_test.go
(oracle_run.sh legacy-prep). Current releases read xl.json only while a drive's format has this algorithm (xlStorage.formatLegacy).
Usage: make_legacy.py <data-root> [format-version]   format-version: 3 (default, only the algorithm changes) | 2 | 1 (old format.json layouts)
Format V1/V2 volumes are migrated to V3 on start (formatErasureMigrate); V2 -> V3 drops the deployment id.
"""
import json
import os
import sys

root = sys.argv[1]
ver = sys.argv[2] if len(sys.argv) > 2 else "3"
DRIVES = 4
formats = []
for d in range(DRIVES):
    p = os.path.join(root, "d%d" % (d + 1), ".minio.sys", "format.json")
    f = json.load(open(p))
    f["xl"]["distributionAlgo"] = "CRCMOD"
    formats.append((p, f))
for p, f in formats:
    if ver == "2":
        f["xl"]["version"] = "2"
    elif ver == "1":
        sets = f["xl"]["sets"][0]
        f = {"version": "1", "format": "xl", "xl": {"version": "1", "drive": f["xl"]["this"], "jbod": sets}}
    json.dump(f, open(p, "w"), separators=(",", ":"))
# leftovers of earlier runs: temp files (cleaned on start: tmp -> tmp-old -> removed) and, for format V1/V2, the nested multipart layout
# .minio.sys/multipart/<bucket>/<object>/<uploadID>/ that V2 -> V3 moves to tmp/.trash (the V3 layout is sha256(bucket/object)/uploadID)
for d in range(DRIVES):
    sysdir = os.path.join(root, "d%d" % (d + 1), ".minio.sys")
    for sub in ("tmp/6f1c5d1e-8c1b-4d3a-9a55-0d4f3a0b6a11", "tmp-old/0b9c1a3c-7ad8-4a2b-8f35-8c7a1f6a9e22"):
        os.makedirs(os.path.join(sysdir, sub), exist_ok=True)
        open(os.path.join(sysdir, sub, "part.1"), "wb").write(b"x" * 100)
    if ver in ("1", "2"):
        up = os.path.join(sysdir, "multipart", "plain", "oldobj", "5b8a8c0e-4a5e-4c4e-9a0e-1a2b3c4d5e6f")
        os.makedirs(up, exist_ok=True)
        open(os.path.join(up, "part.1"), "wb").write(b"y" * 1000)
        open(os.path.join(up, "xl.json"), "w").write('{"version":"1.0.0","format":"xl","parts":[]}')
print("format.json rewritten: CRCMOD, xl format version", ver)
