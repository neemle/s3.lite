"""TEMPORARY (DOS-318): what the Python bed says about the drives and looks of a run, written as files that
side_by_side.sh compares with what bed-reader and judge.sh say. Removed once the evidence is in the CI log."""
import glob
import json
import os
import sys

sys.path.insert(0, "/bed")
import disk  # noqa: E402
import known  # noqa: E402
import observe  # noqa: E402
import records  # noqa: E402
import structure  # noqa: E402
import sites  # noqa: E402
import tier  # noqa: E402
from server import KMS_KEY  # noqa: E402

OUT, DRIVES, SIDE = "/out", "/out/drives", "/out/side"
SITE_IDS = {"1": "<A>", "2": "<B>"}
PAIRS = [("1-write", "1-control", 0), ("1-write", "2-takeover", 1), ("3-continue", "4-handback", 0),
         ("4-after-writes", "5-again", 1)]


def save(name, value):
    with open("%s/%s" % (SIDE, name), "w") as f:
        json.dump(value, f, default=str)


def attempt(act):
    try:
        return act()
    except Exception as e:  # noqa: BLE001
        print("python cannot: %r" % e)
        return {"failed": True}


def drive_sets():
    """{name: [drive, ...]} of every server the run had"""
    sets = {}
    for directory, names, _ in os.walk(DRIVES):
        base = os.path.basename(directory)
        if any(n == "d1" for n in names):
            sets[os.path.relpath(directory, DRIVES).replace("/", "_")] = sorted(
                os.path.join(directory, n) for n in names if n[0] == "d")
        if base == "helper":
            sets[os.path.relpath(directory, DRIVES).replace("/", "_")] = [directory]
    return sets


def record_paths(drives):
    found = set()
    for root in drives:
        system = os.path.join(root, disk.SYS)
        for directory, _, names in os.walk(system):
            rel = os.path.relpath(directory, system)
            if "xl.meta" in names and (rel.startswith("config/") or rel.endswith(".metadata.bin")):
                found.add(rel)
    return sorted(found)


def stored(drives, relative):
    record = records.read(drives, relative)
    seen = records.comparable(record, relative, KMS_KEY) if record is not None else None
    return {"comparable": seen, "document": records.document(record, SITE_IDS)}


def verdicts(manifest):
    """the number of findings of the site state and tier checks, on the drives as they are and against wrong expectations"""
    for name, drives in sorted(drive_sets().items()):
        rel = [os.path.relpath(d, DRIVES) for d in drives]
        if name.startswith("site-"):
            # the directory of a site is <root>/<site>/d<n>
            case, site = os.path.dirname(os.path.dirname(drives[0])), name.rsplit("_", 1)[1]
            real = {s: sites.deployment_id(os.path.join(case, s, "d1")) for s in sites.SITES}
            data = records.read(drives, records.SITE_STATE)["data"]
            for tag, ids in (("good", real), ("swapped", {"siteA": real["siteB"], "siteB": real["siteA"]})):
                out = "site-%s-%s.json" % (name, tag)
                save(out, len(sites.stored_problems(data, ids, site, True)))
                manifest.append(["site", out, json.dumps(ids), site] + rel)
        elif records.read(drives, records.TIER_CONFIG) is not None:
            kms = KMS_KEY if records.sealed(records.read(drives, records.TIER_CONFIG)) else None
            for tag, account in tier.ACCOUNTS.items():
                out = "tier-%s-%s.json" % (name, tag)
                save(out, len(tier.stored(drives, account, kms)[1]))
                manifest.append(["tier", out, "true" if kms else "false", account[0], account[1]] + rel)


def main():
    os.makedirs(SIDE, exist_ok=True)
    manifest = []
    for name, drives in sorted(drive_sets().items()):
        for i, drive in enumerate(drives):
            out = "structure-%s-%d.json" % (name, i)
            save(out, attempt(lambda: disk.structure(drive)))
            manifest.append(["structure", out, os.path.relpath(drive, DRIVES)])
        for n, relative in enumerate(record_paths(drives)):
            out = "record-%s-%d.json" % (name, n)
            save(out, attempt(lambda: stored(drives, relative)))
            manifest.append(["record", out, relative] + [os.path.relpath(d, DRIVES) for d in drives])
        changes = disk.changes({}, disk.files(drives))
        save("changes-%s.json" % name, changes)
        manifest.append(["changes", "changes-%s.json" % name] + [os.path.relpath(d, DRIVES) for d in drives])
        save("damage-%s.json" % name, disk.planted_damage(drives))
        manifest.append(["damage", "damage-%s.json" % name] + [os.path.relpath(d, DRIVES) for d in drives])
    verdicts(manifest)
    for case in sorted(glob.glob(OUT + "/*-first")):
        kind = case.rsplit("-", 2)[1]
        for older, newer, second in PAIRS:
            paths = ["%s/%s.json" % (case, label) for label in (older, newer)]
            if not all(os.path.exists(p) for p in paths):
                continue
            reader = ("ours" if kind == "original" else "original") if second else kind
            a, b = (json.load(open(p)) for p in paths)
            found = observe.diff(a, b)
            out = "look-%s-%s.json" % (os.path.basename(case), newer)
            save(out, {"differences": found, "unexpected": known.unexpected(reader, newer, found)})
            manifest.append(["look", out, reader, newer] + [os.path.relpath(p, OUT) for p in paths])
    for a in sorted(glob.glob(OUT + "/*-original-first/structure-fresh.json")):
        b = a.replace("-original-first", "-ours-first")
        found = structure.diff(json.load(open(a)), json.load(open(b)))
        out = "judged-%s.json" % os.path.basename(os.path.dirname(a))
        save(out, {"differences": found, "unexplained": structure.unexplained(found)})
        manifest.append(["judged", out, os.path.relpath(a, OUT), os.path.relpath(b, OUT)])
    with open(SIDE + "/manifest.tsv", "w") as f:
        f.writelines("\t".join(line) + "\n" for line in manifest)


main()
