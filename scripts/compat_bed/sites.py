"""Two sites in site replication: the first server sets it up, the second takes both over, reads and edits, the first takes
both back. What a site answers about the replication has to stay the same across a takeover, and the stored state document
(config/site-replication/state.json) is kept for the comparison of the two writers."""
import json
import os
import shutil
import subprocess
import time

import admin as admin_api
import records
from server import ROOT_PASSWORD, ROOT_USER, Server

SITES = {"siteA": 9200, "siteB": 9300}  # the endpoints are stored in the state: every turn uses the same
PEER_FIELDS = ("endpoint", "name", "deploymentID", "sync", "defaultbandwidth", "replicate-ilm-expiry")


def endpoint(site):
    return "https://127.0.0.1:%d" % SITES[site]


class RestSites:
    """site replication through this server's admin REST"""

    def __init__(self):
        self.rest = admin_api.Rest(endpoint("siteA"))

    def add(self):
        sites = [{"name": s, "endpoints": endpoint(s), "accessKey": ROOT_USER, "secretKey": ROOT_PASSWORD} for s in SITES]
        answer = self.rest.call("PUT", "/site-replication", sites).json()
        if not answer.get("success"):
            raise RuntimeError("add: %s" % answer)

    def edit(self, peer, sync, limit):
        bandwidth = {"bandwidthLimitPerBucket": limit, "set": True}
        body = {"deploymentID": peer, "sync": sync, "defaultbandwidth": bandwidth, "endpoint": ""}
        answer = self.rest.call("PUT", "/site-replication/edit", body).json()
        if not answer.get("success"):
            raise RuntimeError("edit: %s" % answer)

    def info(self):
        return self.rest.call("GET", "/site-replication").json()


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
        self.client.run("admin", "replicate", "update", "siteA", "--deployment-id", peer, "--bucket-bandwidth", str(limit))

    def info(self):
        args = [self.client.binary, "--insecure", "--json", "admin", "replicate", "info", "siteA"]
        out = subprocess.run(args, capture_output=True, text=True, timeout=60).stdout
        return json.JSONDecoder().raw_decode(out[out.index("{"):])[0]


def answer(info):
    """one shape for both admin APIs"""
    peers = sorted(info.get("sites") or [], key=lambda p: p.get("name", ""))
    return {"enabled": info.get("enabled"), "name": info.get("name"),
            "serviceAccountAccessKey": info.get("serviceAccountAccessKey"),
            "sites": [{k: p.get(k) for k in PEER_FIELDS} for p in peers]}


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
        servers = []
        try:
            for s in SITES:
                log = "%s/site-%s-%s-%s.log" % (self.dir, label, s, kind.name)
                servers.append(Server(kind, self.drives[s], log, port=SITES[s], kms=self.kms).wait_ready())
            return act(self.sites(kind))
        finally:
            for server in servers:
                server.stop()

    def state(self, label):
        """the stored state of the first site: printed, and reduced to what both writers must produce"""
        record = records.read(self.drives["siteA"], records.SITE_STATE)
        text = record["data"].decode("utf-8", "replace") if record and "data" in record else str(record)
        print("  [site %s] stored state: %s" % (label, text), flush=True)
        self.report["state " + label] = records.document(record)

    def expect(self, label, want, got):
        self.report["answer " + label] = got
        if want != got:
            self.failures.append([label, want, got])
            print("  [site %s] FAILED: expected %s, got %s" % (label, want, got), flush=True)

    def run(self, first, second):
        def set_up(api):
            api.add()
            time.sleep(5)
            return answer(api.info())

        written = self.turn(first, "1-add", set_up)
        if not written["sites"]:
            raise RuntimeError("%s did not set up site replication: %s" % (first.name, written))
        self.state("1-add")
        peer = written["sites"][1]["deploymentID"]

        def change(api):
            self.expect("2-takeover by " + second.name, written, answer(api.info()))
            api.edit(peer, "enable", 2000000000)
            time.sleep(3)
            return answer(api.info())

        edited = self.turn(second, "2-edit", change)
        self.state("2-edit")
        self.expect("2-edit applied", "enable", edited["sites"][1]["sync"])
        self.turn(first, "3-handback", lambda api: self.expect("3-handback to " + first.name, edited, answer(api.info())))
        json.dump(self.report, open(self.dir + "/site.json", "w"), indent=1, default=str)
        return self.report
