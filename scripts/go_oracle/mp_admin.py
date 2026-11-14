"""Pool / rebalance / usage admin calls: mp_admin.py <endpoint> <cmd> [args]
  pools                       GET pools/list
  status <pool>               GET pools/status?pool=<pool>   (pool = endpoint command line argument or, with by-id, an index)
  decom <pool>                POST pools/decommission?pool=<pool>
  cancel <pool>               POST pools/cancel?pool=<pool>
  rebal-start|rebal-status|rebal-stop
  usage                       GET datausageinfo
"""
import json
import sys

from mp_lib import admin

ep, cmd = sys.argv[1], sys.argv[2]
arg = sys.argv[3] if len(sys.argv) > 3 else ""
byid = {"by-id": "true"} if arg.isdigit() else {}
routes = {
    "pools": ("GET", "/pools/list", {}),
    "status": ("GET", "/pools/status", {"pool": arg, **byid}),
    "decom": ("POST", "/pools/decommission", {"pool": arg, **byid}),
    "cancel": ("POST", "/pools/cancel", {"pool": arg, **byid}),
    "rebal-start": ("POST", "/rebalance/start", {}),
    "rebal-status": ("GET", "/rebalance/status", {}),
    "rebal-stop": ("POST", "/rebalance/stop", {}),
    "usage": ("GET", "/datausageinfo", {}),
}
method, path, q = routes[cmd]
r = admin(ep, method, path, q)
body = r.text
def strip(o):
    if isinstance(o, dict):
        return {k: strip(v) for k, v in o.items() if k != "lastUpdate"}
    return [strip(x) for x in o] if isinstance(o, list) else o


try:
    body = json.dumps(strip(r.json()) if cmd == "usage" else r.json(), sort_keys=True, indent=1 if cmd == "usage" else None)
except ValueError:
    pass
print("HTTP %d %s" % (r.status_code, body))
