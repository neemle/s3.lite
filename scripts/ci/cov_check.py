#!/usr/bin/env python3
"""CI coverage gate over the export of ONE whole-workspace `--lib` run (scripts/cov_run.sh workspace <name>).

    python3 scripts/ci/cov_check.py .check/cov/workspace.summary.json     # check every crate against arch/coverage/<crate>.json
    python3 scripts/ci/cov_check.py --list                                # print what is checked, what is exempt, what has its own run

Every workspace crate (crates/*/Cargo.toml) is held to its own baseline with scripts/cov_ratchet.py check, exactly as
`cov_run.sh pkg <crate>` does after its own run:
  - a crate the crate map marks `coverage = "exempt"` is listed as EXEMPT and not judged (s3lite-notify-adapters);
  - s3lite-testkit and the root package s3lite cannot be judged by a workspace run (feature unification adds code that
    s3lite-testkit alone does not compile; the root package is a binary without a --lib target): OWN_RUN names them, the
    testkit gets its own `cov_run.sh pkg s3lite-testkit --unit` job, the root package is not gated (gate null, 6 lines);
  - a crate whose baseline lists no file (nothing to instrument) is judged only when the export has files of it;
  - any other crate without a baseline fails: a new crate must bring its baseline.
Exit code: 0 all crates pass, 1 a ratchet failed or a crate has no baseline, 2 bad usage.
"""
import argparse
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
SCRIPTS = os.path.dirname(HERE)
ROOT = os.path.dirname(SCRIPTS)
sys.path.insert(0, SCRIPTS)
import cov_lib  # noqa: E402
import cov_ratchet  # noqa: E402

OWN_RUN = {
    "s3lite-testkit": "its own run: the workspace run unifies features and compiles code the crate alone does not",
    "s3lite": "binary-only root package: no --lib target, baseline 0 of 6 lines, gate null",
}


def workspace_crates(root):
    crates_dir = os.path.join(root, "crates")
    return sorted(d for d in os.listdir(crates_dir) if os.path.isfile(os.path.join(crates_dir, d, "Cargo.toml")))


def plan(root=ROOT):
    """(judged, exempt, own_run, missing): the crate names of each group."""
    cmap = cov_lib.CrateMap.load(os.path.join(root, "arch", "coverage", "crate_map.toml"))
    baselines = {f[:-5] for f in os.listdir(os.path.join(root, "arch", "coverage")) if f.endswith(".json")}
    judged, exempt, own, missing = [], [], [], []
    for crate in sorted(set(workspace_crates(root)) | baselines):
        if cmap.exempt_reason(crate):
            exempt.append(crate)
        elif crate in OWN_RUN:
            own.append(crate)
        elif crate in baselines:
            judged.append(crate)
        else:
            missing.append(crate)
    return judged, exempt, own, missing


def empty_baseline(crate):
    with open(os.path.join(ROOT, "arch", "coverage", crate + ".json"), encoding="utf-8") as fh:
        return not json.load(fh).get("files")


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("json", nargs="?", help="cargo llvm-cov --json --summary-only export of the whole workspace")
    ap.add_argument("--list", action="store_true")
    args = ap.parse_args(argv)
    judged, exempt, own, missing = plan()
    if args.list or not args.json:
        print("checked (%d): %s" % (len(judged), " ".join(judged)))
        print("exempt (%d): %s" % (len(exempt), " ".join(exempt)))
        print("own run (%d): %s" % (len(own), " ".join("%s (%s)" % (c, OWN_RUN[c]) for c in own)))
        print("no baseline (%d): %s" % (len(missing), " ".join(missing)))
        return 0 if args.list and not missing else (1 if missing else 2)
    status = 0
    for crate in missing:
        print("crate %s: FAIL no baseline arch/coverage/%s.json (cov_ratchet.py update --crate %s)" % (crate, crate, crate))
        status = 1
    measured = {cov_lib.CrateMap.load().crate_of(rel) for rel in cov_lib.read_export(args.json, ROOT)}
    judged = [c for c in judged if c in measured or not empty_baseline(c)]
    crate_args = [a for c in judged + exempt for a in ("--crate", c)]
    status = max(status, cov_ratchet.main(["check", args.json, "--top", "3"] + crate_args))
    print("coverage: %d crates judged, %d exempt, %d on their own run, %d without baseline" % (len(judged), len(exempt), len(own), len(missing)))
    return status


if __name__ == "__main__":
    sys.exit(main())
