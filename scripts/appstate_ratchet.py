#!/usr/bin/env python3
"""Burn-down ratchet of the AppState god object (owner directive 2026-11-22).

The services take `&AppState` and read `app.<slice>.<field>` (and, once the registry exists, `app.<slice>()` or
`AppState::slice::<T>()`): a god object and a service locator.  Both are scaffolding that has to go: every crate gets its
dependencies by constructor injection (a struct with `Arc<dyn Port>` fields built by the composition root).  This script counts,
per crate, the uses in non-test sources and compares them with arch/appstate_baseline.json; a count may only go down, a crate
that is not in the baseline starts at zero.  The target is zero everywhere except s3lite-app (the composition root).

    python scripts/appstate_ratchet.py check      # exit 1 when a count rose
    python scripts/appstate_ratchet.py update     # write the baseline (refuses to raise a count unless --force)
    python scripts/appstate_ratchet.py report     # the table
"""
import json
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BASELINE = os.path.join(ROOT, "arch", "appstate_baseline.json")
SLICES = "rt|cfg|iam|buckets|notify|repl|ilm|tiers|batch|scanner|heal|infra|tele|life"
PATTERNS = {
    "app_state_type": re.compile(r"\bAppState\b"),
    # a field that only shares a slice's name (`self.batch.as_ref()` of a Kafka target, `info.buckets.clone()`) is no slice: the
    # Option and Clone adapters are never called on a slice of the process state
    "slice_field": re.compile(r"\.(?:%s)\.(?!(?:as_ref|as_mut|as_deref|is_none|is_some|clone)\b)[a-z_][a-z_0-9]*" % SLICES),
    "slice_accessor": re.compile(r"\.(?:%s)\(\)\.[a-z_]|\.slice::<" % SLICES),
    # the owner cells of the process facts and the settings (HostCells, DOS-106): written by the composition root, the config
    # applier and the test beds; every other reader goes through the ports of HostPorts
    "owner_cells": re.compile(r"\.cells\b"),
}
COMPOSITION_ROOT = {"s3lite-app", "s3lite"}
# The hubs of the server core (DOS-101..106) and the crate that owns each: a mention of the concrete type outside its owner is a
# consumer that was not switched to the narrow ports (s3lite-ports::hubs, core hub_ports).  The count may only go down; the
# composition root and the facade are exempt.
HUBS = {
    "IAMSys": ("s3lite-iam",),
    "IAMStoreSys": ("s3lite-iam", "s3lite-iam-store"),
    "NotificationSys": ("s3lite-notify-svc",),
    "SiteReplicationSys": ("s3lite-site-repl", "s3lite-site-repl-metrics"),
    "ErasureServerPools": ("s3lite-pools", "s3lite-pool-admin", "s3lite-pool-listing", "s3lite-restore", "s3lite-sets"),
    "ReplicationPool": ("s3lite-replication",),
    "ReplicationStats": ("s3lite-replication", "s3lite-replication-state"),
    "BucketTargetSys": ("s3lite-replication", "s3lite-replication-state"),
    "ApiConfig": ("s3lite-service-core",),
}
HUB_EXEMPT = {"s3lite-app", "s3lite", "s3lite-services", "s3lite-testkit"}
# an import names a type, it is no use of it: cutting a file into pieces repeats the `use` lines, so they are not counted
USE_ITEM = re.compile(r"^[ 	]*(?:pub(?:\([^)]*\))?[ 	]+)?use[ 	][^;]*;", re.M)
STRING_LITERAL = re.compile(r'"(?:[^"\\\n]|\\.)*"')
HUB_RX = re.compile(r"\b(%s)\b" % "|".join(HUBS))


def count():
    out = {}
    crates = [("s3lite", ROOT)] + [(d, os.path.join(ROOT, "crates", d)) for d in sorted(os.listdir(os.path.join(ROOT, "crates")))]
    for name, base in crates:
        src = os.path.join(base, "src")
        if not os.path.isdir(src):
            continue
        row = {k: 0 for k in PATTERNS}
        row["hub_concrete"] = 0
        for r, dirs, files in os.walk(src):
            dirs[:] = [d for d in dirs if d not in ("tests", "testkit") and not d.endswith("_tests")]  # a cut test module is a folder `<unit>_tests/`
            for f in files:
                if not f.endswith(".rs") or f.endswith("_tests.rs") or f == "tests.rs":
                    continue
                with open(os.path.join(r, f), encoding="utf8", errors="ignore") as fh:
                    text = USE_ITEM.sub("", fh.read())
                for k, rx in PATTERNS.items():
                    row[k] += len(rx.findall(text))
                if name not in HUB_EXEMPT:
                    # a hub type inside a string literal is a wire or field name, not a use of the type
                    code = STRING_LITERAL.sub('""', text)
                    row["hub_concrete"] += sum(1 for h in HUB_RX.findall(code) if name not in HUBS[h])
        if any(row.values()):
            out[name] = row
    return out


def main():
    cmd = sys.argv[1] if len(sys.argv) > 1 else "check"
    force = "--force" in sys.argv
    now = count()
    if cmd == "report":
        for name, row in now.items():
            print("%-32s %s%s" % (name, row, "  (composition root)" if name in COMPOSITION_ROOT else ""))
        print("total", {k: sum(r[k] for r in now.values()) for k in list(PATTERNS) + ["hub_concrete"]})
        return 0
    base = {}
    if os.path.exists(BASELINE):
        with open(BASELINE, encoding="utf8") as fh:
            base = json.load(fh)
    if cmd == "update":
        for name, row in now.items():
            for k, v in row.items():
                if v > base.get(name, {}).get(k, 10 ** 9) and not force:
                    print("refusing to raise %s %s: %d > %d" % (name, k, v, base[name][k]))
                    return 1
        with open(BASELINE, "w", encoding="utf8") as fh:
            json.dump(now, fh, indent=1, sort_keys=True)
            fh.write("\n")
        print("baseline written:", {k: sum(r[k] for r in now.values()) for k in list(PATTERNS) + ["hub_concrete"]})
        return 0
    bad = []
    for name, row in now.items():
        for k, v in row.items():
            if v > base.get(name, {}).get(k, 0):
                bad.append("%s %s: %d (baseline %d)" % (name, k, v, base.get(name, {}).get(k, 0)))
    for b in bad:
        print("AppState ratchet:", b)
    print("appstate ratchet:", "FAILED" if bad else "ok", {k: sum(r[k] for r in now.values()) for k in list(PATTERNS) + ["hub_concrete"]})
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
