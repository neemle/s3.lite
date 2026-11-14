"""Goroutine dump of a Go reference server: mp_prof.py <endpoint> <out.zip>  (admin profiling start goroutines + download)."""
import sys

from mp_lib import admin

ep, out = sys.argv[1], sys.argv[2]
r = admin(ep, "POST", "/profiling/start", {"profilerType": "goroutines"})
print("start", r.status_code, r.text[:200])
r = admin(ep, "GET", "/profiling/download")
print("download", r.status_code, len(r.content))
open(out, "wb").write(r.content)
