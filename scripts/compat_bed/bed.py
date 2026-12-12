"""The turns of the bed. For every drive layout and for each server as the first writer:

  1 first writes the data set            (control: first restarts on a copy of its own drives, which gives the noise floor)
  2 second takes the drives over, reads  (erasure: also on a copy with two drives' objects gone, so parity must decode)
  3 second writes on top
  4 first takes the drives back, reads, writes on top
  5 second reads once more

Every read is compared with what the last writer itself showed. Findings go to /out/report.txt and /out/report.json."""
import json
import os
import re
import shutil
import sys
import time
import traceback

import admin as admin_api
import data_admin
import data_initial
import data_modify
import disk
import known
import observe
import s3util
import sites
import tier
from server import KMS_KEY, Kind, Server, make_certs, ours_env, scan_log, stop_leftovers

OUT = "/out"
LAYOUTS = {"single": (1, True), "erasure": (4, True), "nokms": (1, False)}
ADMIN_CLIENT = os.environ.get("ADMIN_CLIENT")


class Context:
    def __init__(self, drives, kms):
        self.drives, self.kms = drives, kms
        self.webhook_arn = "arn:minio:sqs::BED:webhook"
        self.pending, self.versions, self.creds, self.aborted = {}, {}, {}, []
        self.users, self.groups, self.policies, self.svcs, self.quotas = set(), set(), set(), set(), set()


class Case:
    def __init__(self, layout, first, second):
        self.name = "%s, %s writes first" % (layout, first.name)
        self.dir = "%s/%s-%s-first" % (OUT, layout, first.name)
        shutil.rmtree(self.dir, ignore_errors=True)
        os.makedirs(self.dir)
        n, kms = LAYOUTS[layout]
        self.first, self.second, self.ctx = first, second, Context(n, kms)
        self.root = "/drives/%s-%s" % (layout, first.name)
        shutil.rmtree(self.root, ignore_errors=True)
        self.drives = ["%s/d%d" % (self.root, i) for i in range(1, n + 1)]
        for d in self.drives:
            os.makedirs(d)
        self.report = {"case": self.name, "steps": {}}
        self.unexpected = []  # differences between what one server wrote and the other reads that known.py does not accept
        self.failures, self.records = [], {}  # failed checks; the stored tier configuration at each turn that keeps it

    def fail(self, what):
        self.failures.append(what)
        self.note("FAILED", self.failures)
        print("  FAILED: %s" % what, flush=True)

    def note(self, key, value):
        self.report["steps"][key] = value
        json.dump(self.report, open(self.dir + "/report.json", "w"), indent=1, default=str)

    def save(self, name, value):
        json.dump(value, open("%s/%s.json" % (self.dir, name), "w"), indent=1, default=str, sort_keys=True)

    def start(self, kind, label, drives=None):
        print("  [%s] start %s" % (label, kind.name), flush=True)
        s = Server(kind, drives or self.drives, "%s/%s-%s.log" % (self.dir, label, kind.name), kms=self.ctx.kms)
        s.wait_ready()
        if kind.admin == "client" and ADMIN_CLIENT:
            s = self.repair(s, kind, label, drives)
        return s

    def repair(self, s, kind, label, drives):
        """a configuration the original cannot parse keeps its IAM unloaded and hides every later check: report it as the
        finding it is, reset that one subsystem with the admin client, restart (BED_REPAIR=0 leaves the state as found)"""
        time.sleep(4)
        bad = sorted({line for line in open(s.logfile, encoding="utf-8", errors="replace") if "found invalid keys" in line})
        if not bad:
            return s
        self.note(label + ": " + kind.name + " cannot load the stored configuration", [x.strip()[:400] for x in bad[:5]])
        print("  [%s] %s cannot load the stored configuration" % (label, kind.name), flush=True)
        if os.environ.get("BED_REPAIR", "1") != "1":
            return s
        subsystems = sorted({m for x in bad for m in re.findall(r"for '([a-z_]+)(?::[^']*)?' sub-system", x)})
        client = admin_api.Client(ADMIN_CLIENT, s.endpoint)
        result = {}
        for sub in subsystems:
            try:
                client.run("admin", "config", "reset", "s", sub)
                result[sub] = "reset"
            except Exception as e:  # noqa: BLE001
                result[sub] = str(e)[:200]
        self.note(label + ": repair applied", result)
        s.stop()
        s = Server(kind, drives or self.drives, "%s/%s-%s-repaired.log" % (self.dir, label, kind.name), kms=self.ctx.kms)
        return s.wait_ready()

    def stop(self, server, label):
        code = server.stop()
        panics, errors = scan_log(server.logfile)
        self.note(label + "/stop", {"exit": code, "panics": panics, "error lines": errors})
        damage = disk.planted_damage(self.drives) if self.planted else []
        if damage:
            self.note(label + "/planted records damaged", damage)

    def admin(self, kind, server):
        if kind.admin == "rest":
            return admin_api.Rest(server.endpoint)
        return admin_api.Client(ADMIN_CLIENT, server.endpoint) if ADMIN_CLIENT else None

    def look(self, server, kind, label, expected=None, against=""):
        time.sleep(2)
        got = observe.everything(server, self.admin(kind, server), self.ctx)
        self.save(label, got)
        if expected is not None:
            d = observe.diff(expected, got)
            self.note("%s: differences from %s" % (label, against), [list(x) for x in d])
            bad = known.unexpected(kind.name, label, d)
            if bad:
                self.unexpected.extend([label] + list(x) for x in bad)
                self.note("%s: UNEXPECTED differences" % label, [list(x) for x in bad])
            print("  [%s] %d differences from %s, %d not accepted" % (label, len(d), against, len(bad)), flush=True)
        return got

    planted = False

    def write(self, server, kind, label, turn):
        op = s3util.Ops()
        c = s3util.client(server.endpoint)
        admin = self.admin(kind, server)
        if turn is None:
            data_initial.write_initial(op, c, self.ctx)
            if admin:
                data_admin.initial(op, admin, self.ctx, server.endpoint, c)
        else:
            data_modify.modify(op, c, self.ctx, turn)
            if admin:
                data_admin.modify(op, admin, self.ctx, server.endpoint, turn)
        self.note("%s: operations refused by %s" % (label, kind.name), op.failed())
        for name, result in op.failed().items():
            if name.startswith("admin/tier"):
                self.fail("%s: %s refused by %s: %s" % (label, name, kind.name, result))
        print("  [%s] %d operations, %d refused" % (label, len(op.results), len(op.failed())), flush=True)

    def run(self):
        first, second = self.first, self.second
        helper = Server(HELPER_KIND[0], [self.root + "/helper"], self.dir + "/helper.log", port=9100)
        helper.wait_ready()
        h = s3util.client(helper.endpoint)
        helper_admin = self.admin(HELPER_KIND[0], helper)
        if helper_admin:
            tier.add_accounts(helper_admin)
        for b in ("tierdst", "repldst"):
            h.create_bucket(Bucket=b)
        h.put_bucket_versioning(Bucket="repldst", VersioningConfiguration={"Status": "Enabled"})
        try:
            self.turns(first, second)
        finally:
            helper.stop()

    def turns(self, first, second):
        s = self.start(first, "1-write")
        self.write(s, first, "1-write", None)
        o1 = self.look(s, first, "1-write")
        self.stop(s, "1-write")
        self.keep_records("1-write", tier.FIRST_ACCOUNT)
        self.save("structure-fresh", disk.structure(self.drives[0]))
        disk.plant(self.drives)
        self.planted = True

        # control: the writer on a copy of its own drives; differences here are noise and not about compatibility
        copy = self.root + "-control"
        shutil.rmtree(copy, ignore_errors=True)
        shutil.copytree(self.root, copy, symlinks=True)
        drives = [d.replace(self.root, copy) for d in self.drives]
        before = disk.files(drives)
        s = self.start(first, "1-control", drives)
        self.look(s, first, "1-control", o1, "1-write (same server restarted)")
        self.stop(s, "1-control")
        self.note("1-control: files changed by a read-only run of " + first.name, disk.changes(before, disk.files(drives)))
        shutil.rmtree(copy)

        if len(self.drives) == 4:
            copy = self.root + "-degraded"
            shutil.copytree(self.root, copy, symlinks=True)
            drives = [d.replace(self.root, copy) for d in self.drives]
            for d in drives[:2]:
                for bucket in os.listdir(d):
                    if not bucket.startswith("."):
                        for entry in os.listdir(os.path.join(d, bucket)):
                            shutil.rmtree(os.path.join(d, bucket, entry))
            s = self.start(second, "2-degraded", drives)
            c = s3util.client(s.endpoint)
            got = observe.s3(c, self.ctx)
            bad = {}
            for b, bm in o1["buckets"].items():
                for k, v in bm["versions"].items():
                    if k.startswith("rrs"):  # reduced redundancy has one parity drive: losing two is beyond it
                        continue
                    other = got["buckets"].get(b, {}).get("versions", {}).get(k, {}).get("body")
                    if v.get("body") != other:
                        bad[b + "/" + k] = [v.get("body"), other]
            self.note("2-degraded: bodies %s cannot rebuild from half of the drives" % second.name, bad)
            self.stop(s, "2-degraded")
            shutil.rmtree(copy)

        before = disk.files(self.drives)
        s = self.start(second, "2-takeover")
        self.look(s, second, "2-takeover", o1, "1-write")
        self.stop(s, "2-takeover")
        self.note("2-takeover: files changed by a read-only run of " + second.name, disk.changes(before, disk.files(self.drives)))

        s = self.start(second, "3-continue")
        self.write(s, second, "3-continue", "b")
        o3 = self.look(s, second, "3-continue")
        self.stop(s, "3-continue")
        self.keep_records("3-continue", tier.ACCOUNTS["b"])

        s = self.start(first, "4-handback")
        self.look(s, first, "4-handback", o3, "3-continue")
        self.write(s, first, "4-handback", "a")
        o4 = self.look(s, first, "4-after-writes")
        self.stop(s, "4-handback")
        self.keep_records("4-handback", tier.ACCOUNTS["a"])

        s = self.start(second, "5-again")
        self.look(s, second, "5-again", o4, "4-after-writes")
        self.stop(s, "5-again")

    def keep_records(self, label, account):
        """the tier configuration as the drives hold it: it has to name the account of the last add or edit"""
        record, problems = tier.stored(self.drives, account, KMS_KEY if self.ctx.kms else None)
        print("  [%s] stored tier configuration: %s" % (label, record), flush=True)
        self.save("records-" + label, record)
        self.records[label] = record
        for problem in problems:
            self.fail("%s: %s" % (label, problem))


HELPER_KIND = []


def compare_structure(layout, kinds):
    """the same operations on empty drives: what each server put there"""
    paths = ["%s/%s-%s-first/structure-fresh.json" % (OUT, layout, k.name) for k in kinds]
    if not all(os.path.exists(p) for p in paths):
        return
    a, b = (json.load(open(p)) for p in paths)
    d = observe.diff(a, b)
    json.dump([list(x) for x in d], open("%s/%s-structure-diff.json" % (OUT, layout), "w"), indent=1, default=str)
    print("%s: %d structural differences between the drives written by %s and by %s" % (layout, len(d), kinds[0].name, kinds[1].name))


def site_cases(layout, kinds, orders):
    """site replication over two sites, each server first; then the stored state of the two writers is compared"""
    drive_count, kms = LAYOUTS[layout]
    states, failed = {}, 0
    for name in orders:
        first, second = kinds[name], kinds["ours" if name == "original" else "original"]
        print("=== %s, %s writes first, site replication" % (layout, first.name), flush=True)
        directory, root = "%s/%s-%s-first" % (OUT, layout, name), "/drives/site-%s-%s" % (layout, name)
        case = sites.SiteCase(directory, root, drive_count, kms, ADMIN_CLIENT)
        try:
            states[name] = case.run(first, second)
        except Exception as e:  # noqa: BLE001
            failed = 1
            print("  ABORTED: %s" % traceback.format_exc(), flush=True)
        failed = 1 if case.failures else failed
        stop_leftovers()
    return sites.compare_writers(layout, states) | failed


def main():
    make_certs()
    ours = Kind("ours", os.environ["OURS_BIN"], ours_env(), os.environ.get("OURS_ADMIN", "rest"))
    if os.environ.get("BED_SELF") == "1":
        original = Kind("original", ours.binary, ours.extra_env, ours.admin)
        print("SELF CHECK: the server under test plays both sides; this proves nothing about compatibility")
    else:
        original = Kind("original", os.environ["ORIGINAL_BIN"], {}, "client")
    HELPER_KIND.append(original)
    kinds = {"original": original, "ours": ours}
    failed = 0
    for layout in os.environ.get("BED_LAYOUTS", "single erasure nokms").split():
        for a, b in (("original", "original"), ("original", "ours"), ("ours", "original"), ("ours", "ours")):
            print("=== DIAG %s then %s" % (a, b), flush=True)
            case = sites.SiteCase("%s/diag-%s-%s" % (OUT, a, b), "/drives/diag-%s-%s" % (a, b), LAYOUTS[layout][0], LAYOUTS[layout][1], ADMIN_CLIENT)
            try:
                case.run(kinds[a], kinds[b])
            except Exception:  # noqa: BLE001
                print(traceback.format_exc(), flush=True)
            stop_leftovers()
        continue
        written = {}
        for name in os.environ.get("BED_FIRST", "original ours").split():
            case = Case(layout, kinds[name], kinds["ours" if name == "original" else "original"])
            print("=== " + case.name, flush=True)
            try:
                case.run()
            except Exception as e:  # noqa: BLE001
                failed = 1
                case.note("ABORTED", traceback.format_exc())
                print("  ABORTED: %s" % e, flush=True)
            if case.unexpected:
                failed = 1
                print("  FAILED: %d differences that known.py does not accept (first: %s)" % (len(case.unexpected), str(case.unexpected[0])[:300]), flush=True)
            failed = 1 if case.failures else failed
            written[name] = case.records
            stop_leftovers()
        compare_structure(layout, [original, ours])
        failed |= tier.compare_writers(layout, written)
        failed |= site_cases(layout, kinds, os.environ.get("BED_FIRST", "original ours").split())
    return failed


if __name__ == "__main__":
    sys.exit(main())
