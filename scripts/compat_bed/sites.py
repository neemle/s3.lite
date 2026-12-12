"""Two sites in site replication: the first server sets it up, the second takes both over, reads and edits, the first
takes both back. What each site answers about the replication has to stay the same across a takeover, the state document
each site stores (config/site-replication/state.json) has to list both sites under their deployment ids, and the two
writers' documents are compared."""
import json
import os
import shutil
import subprocess
import time

import admin as admin_api
import disk
import records
from server import ROOT_PASSWORD, ROOT_USER, Server

SITES = {"siteA": 9200, "siteB": 9300}  # the endpoints are stored in the state: every turn uses the same
PEER_FIELDS = ("endpoint", "name", "deploymentID", "sync", "defaultbandwidth", "replicate-ilm-expiry")
# The second server edits twice through siteA: sync mode and bandwidth limit of the peer siteB, which each site keeps for
# itself (siteA only), and the replication of expiry rules, which every site of the setup stores.
EDITED, LIMIT = "siteB", 2000000000
STATES = ["%s %s" % (turn, site) for turn in ("1-add", "2-edit", "3-handback") for site in SITES]
# what a server logs when it cannot read a stored policy; the original then loads no identity at all
IAM_LOAD_ERRORS = ("unable to load the policy doc", "Unable to initialize IAM")


def endpoint(site):
    return "https://127.0.0.1:%d" % SITES[site]


class RestSites:
    """site replication through this server's admin REST"""

    def __init__(self):
        self.rest = admin_api.Rest(endpoint("siteA"))

    def add(self):
        root = {"accessKey": ROOT_USER, "secretKey": ROOT_PASSWORD}
        sites = [{"name": s, "endpoints": endpoint(s), **root} for s in SITES]
        answer = self.rest.call("PUT", "/site-replication", sites).json()
        if not answer.get("success"):
            raise RuntimeError("add: %s" % answer)

    def edit(self, peer, sync, limit):
        bandwidth = {"bandwidthLimitPerBucket": limit, "set": True}
        body = {"deploymentID": peer, "sync": sync, "defaultbandwidth": bandwidth, "endpoint": ""}
        answer = self.rest.call("PUT", "/site-replication/edit", body).json()
        if not answer.get("success"):
            raise RuntimeError("edit: %s" % answer)

    def replicate_expiry(self):
        answer = self.rest.call("PUT", "/site-replication/edit?enableILMExpiryReplication=true", {}).json()
        if not answer.get("success"):
            raise RuntimeError("edit: %s" % answer)

    def info(self, site):
        return admin_api.Rest(endpoint(site)).call("GET", "/site-replication").json()


class ClientSites:
    """the same through the original admin API, driven by its command line client"""

    def __init__(self, binary):
        self.client = admin_api.Client(binary, endpoint("siteA"))
        for site in SITES:
            self.client.run("alias", "set", site, endpoint(site), ROOT_USER, ROOT_PASSWORD)

    def add(self):
        self.client.run("admin", "replicate", "add", *SITES)

    def edit(self, peer, sync, limit):
        mode = "sync" if sync == "enable" else "async"
        self.client.run("admin", "replicate", "update", "siteA", "--deployment-id", peer, "--mode", mode)
        update = ("admin", "replicate", "update", "siteA", "--deployment-id", peer)
        self.client.run(*update, "--bucket-bandwidth", str(limit))

    def replicate_expiry(self):
        self.client.run("admin", "replicate", "update", "siteA", "--enable-ilm-expiry-replication")

    def info(self, site):
        args = [self.client.binary, "--insecure", "--json", "admin", "replicate", "info", site]
        out = subprocess.run(args, capture_output=True, text=True, timeout=60).stdout
        return json.JSONDecoder().raw_decode(out[out.index("{"):])[0]


def answer(info):
    """one shape for both admin APIs"""
    peers = sorted(info.get("sites") or [], key=lambda p: p.get("name", ""))
    return {"enabled": info.get("enabled"), "name": info.get("name"),
            "serviceAccountAccessKey": info.get("serviceAccountAccessKey"),
            "sites": [{k: p.get(k) for k in PEER_FIELDS} for p in peers]}


def answers(api):
    return {site: answer(api.info(site)) for site in SITES}


def iam_load_errors(log):
    with open(log, encoding="utf-8", errors="replace") as f:
        return [line.strip()[:300] for line in f if any(error in line for error in IAM_LOAD_ERRORS)]


def deployment_id(drive):
    with open(os.path.join(drive, disk.SYS, "format.json"), "rb") as f:
        return json.load(f)["id"]


def stored_problems(data, ids, site, edited):
    """what is wrong with the stored state of `site`; `ids` maps each site to its deployment id"""
    peers = json.loads(data)["srState"]["peers"]
    got = {key: (peer.get("deploymentID"), peer.get("name")) for key, peer in peers.items()}
    want = {i: (i, name) for name, i in ids.items()}
    problems = [] if got == want else ["peers (key: id, name) %s, expected %s" % (got, want)]
    if edited and not all(peer.get("replicate-ilm-expiry") for peer in peers.values()):
        problems.append("the replication of expiry rules is not stored")
    if edited and site == "siteA":
        peer = peers.get(ids[EDITED]) or {}
        have = (peer.get("sync"), (peer.get("defaultbandwidth") or {}).get("bandwidthLimitPerBucket"))
        if have != ("enable", LIMIT):
            problems.append("the edit of %s is not stored: %s" % (EDITED, have))
    return problems


def compare_writers(layout, states):
    """1 when a stored state of one writer is missing or differs from the other writer's"""
    return records.compare_writers(layout, ["state " + s for s in STATES], states)


class SiteCase:
    """one order of the two servers over the drives of two sites"""

    def __init__(self, directory, root, drive_count, kms, client_binary):
        self.dir, self.root, self.kms, self.client_binary = directory, root, kms, client_binary
        shutil.rmtree(root, ignore_errors=True)
        os.makedirs(directory, exist_ok=True)
        self.drives = {s: ["%s/%s/d%d" % (root, s, i) for i in range(1, drive_count + 1)] for s in SITES}
        for drives in self.drives.values():
            for d in drives:
                os.makedirs(d)
        self.report, self.failures = {}, []

    def sites(self, kind):
        return RestSites() if kind.admin == "rest" else ClientSites(self.client_binary)

    def turn(self, kind, label, act):
        """both sites run `kind`, `act` works on its admin API, both stop"""
        print("  [site %s] %s" % (label, kind.name), flush=True)
        servers, logs = [], {}
        try:
            for s in SITES:
                log = logs[s] = "%s/site-%s-%s-%s.log" % (self.dir, label, s, kind.name)
                servers.append(Server(kind, self.drives[s], log, port=SITES[s], kms=self.kms).wait_ready())
            return act(self.sites(kind))
        finally:
            for server in servers:
                server.stop()
            for s, log in logs.items():
                if os.path.exists(log):
                    self.expect("%s %s, policies loaded by %s" % (label, s, kind.name), [], iam_load_errors(log)[:3])

    def state(self, turn, edited=False):
        """the stored state of each site: printed, checked, and reduced to what both writers must produce"""
        ids = {site: deployment_id(drives[0]) for site, drives in self.drives.items()}
        names = {i: "<id of %s>" % site for site, i in ids.items()}
        for site in SITES:
            label = "%s %s" % (turn, site)
            record = records.read(self.drives[site], records.SITE_STATE)
            readable = record is not None and "data" in record
            text = record["data"].decode("utf-8", "replace") if readable else str(record)
            print("  [site %s] stored state: %s" % (label, text), flush=True)
            self.report["state " + label] = records.document(record, names)
            problems = stored_problems(record["data"], ids, site, edited) if readable else ["no readable state: %s" % record]
            self.expect("stored " + label, [], problems)

    def expect(self, label, want, got):
        self.report["answer " + label] = got
        if want != got:
            self.failures.append([label, want, got])
            print("  [site %s] FAILED: expected %s, got %s" % (label, want, got), flush=True)

    def same(self, label, want, got):
        for site in SITES:
            self.expect("%s, %s" % (label, site), want[site], got[site])

    def run(self, first, second):
        def set_up(api):
            api.add()
            time.sleep(5)
            return answers(api)

        written = self.turn(first, "1-add", set_up)
        if not written["siteA"]["sites"]:
            raise RuntimeError("%s did not set up site replication: %s" % (first.name, written))
        self.state("1-add")
        peer = written["siteA"]["sites"][1]["deploymentID"]  # sorted by name: siteB

        def change(api):
            self.same("2-takeover by " + second.name, written, answers(api))
            api.edit(peer, "enable", LIMIT)
            time.sleep(3)
            api.replicate_expiry()
            time.sleep(3)
            return answers(api)

        edited = self.turn(second, "2-edit", change)
        self.state("2-edit", edited=True)
        self.expect("2-edit applied to the peer", "enable", edited["siteA"]["sites"][1]["sync"])
        for site in SITES:
            flags = [p["replicate-ilm-expiry"] for p in edited[site]["sites"]]
            self.expect("2-edit applied, " + site, [True, True], flags)
        self.turn(first, "3-handback", lambda api: self.same("3-handback to " + first.name, edited, answers(api)))
        self.state("3-handback", edited=True)
        json.dump(self.report, open(self.dir + "/site.json", "w"), indent=1, default=str)
        return self.report
