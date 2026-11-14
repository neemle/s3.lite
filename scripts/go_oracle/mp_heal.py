"""Deep recursive heal (dry run, then real) through the admin API and a normalised record of every item:
mp_heal.py <endpoint> <out.json> [timeout-seconds]
The item list is keyed by type/bucket/object/versionId; per item the before/after drive state multiset, parity/data blocks,
disk and set count and the detail text are kept (order of arrival and drive endpoints are not)."""
import collections
import json
import sys
import time

from mp_lib import admin

ep, out = sys.argv[1], sys.argv[2]
timeout = int(sys.argv[3]) if len(sys.argv) > 3 else 900


def states(d):
    return dict(sorted(collections.Counter(x.get("state") for x in (d or {}).get("drives") or []).items()))


res = {}
for dry in (True, False):
    name = "dry" if dry else "real"
    opts = {"recursive": True, "dryRun": dry, "remove": False, "recreate": False, "scanMode": 2, "updateParity": False, "nolock": False}
    r = admin(ep, "POST", "/heal/", {"forceStart": ""}, body=json.dumps(opts))
    if r.status_code != 200:
        res[name] = {"start_error": [r.status_code, r.text[:300]]}
        continue
    tok = r.json()["clientToken"]
    items, summary, failure, t0, polls = {}, "", "", time.time(), 0
    types = collections.Counter()
    while time.time() - t0 < timeout:
        rr = admin(ep, "POST", "/heal/", {"clientToken": tok})
        polls += 1
        if rr.status_code != 200:
            summary = "poll-error-%d" % rr.status_code
            failure = rr.text[:300]
            break
        st = rr.json()
        for it in st.get("Items") or []:
            key = "%s|%s|%s|%s" % (it.get("type"), it.get("bucket"), it.get("object"), it.get("versionId"))
            items[key] = {"detail": it.get("detail"), "data": it.get("dataBlocks"), "parity": it.get("parityBlocks"), "disks": it.get("diskCount"),
                          "sets": it.get("setCount"), "before": states(it.get("before")), "after": states(it.get("after")), "size": it.get("objectSize")}
            types[it.get("type")] += 1
        summary, failure = st.get("Summary"), st.get("FailureDetail")
        if summary in ("finished", "stopped"):
            break
        time.sleep(1)
    res[name] = {"summary": summary, "failure": failure, "items": items, "item_count": sum(types.values()), "types": dict(types),
                 "unique": len(items), "seconds": round(time.time() - t0)}
json.dump(res, open(out, "w"), indent=1, sort_keys=True)
print({k: {kk: v.get(kk) for kk in ("summary", "failure", "item_count", "unique", "seconds", "types")} for k, v in res.items()})
