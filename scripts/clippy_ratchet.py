#!/usr/bin/env python3
"""Ratchet for the rulebook-301 clippy limits.

Reads the JSON that `cargo clippy --message-format=json` prints (one object per line) and counts
violations per (module, lint) for the four limit lints. In ratchet mode it fails when any count
rises above arch/clippy_baseline.json or a new (module, lint) pair appears.

    scripts/dk.sh cargo clippy --message-format=json -- -A clippy::all \
        -W clippy::too_many_arguments -W clippy::cognitive_complexity \
        -W clippy::too_many_lines -W clippy::excessive_nesting > .check/clippy.json
    python scripts/clippy_ratchet.py .check/clippy.json            # check against baseline
    python scripts/clippy_ratchet.py .check/clippy.json --write-baseline
"""
import argparse
import collections
import json
import pathlib
import sys

LINTS = (
    "clippy::too_many_arguments",
    "clippy::cognitive_complexity",
    "clippy::too_many_lines",
    "clippy::excessive_nesting",
    # rustc lint (baseline 0): an un-awaited future or an ignored Result is never acceptable, see tests/lint_must_use.rs.
    "unused_must_use",
)
BASELINE = pathlib.Path(__file__).resolve().parent.parent / "arch" / "clippy_baseline.json"


def module_of(path):
    parts = path.replace("\\", "/").split("/")
    return "/".join(parts[:3]) if len(parts) > 3 else "/".join(parts)


def count(json_path):
    counts = collections.Counter()
    for line in open(json_path, encoding="utf-8"):
        try:
            msg = json.loads(line)
        except ValueError:
            continue
        if msg.get("reason") != "compiler-message":
            continue
        body = msg["message"]
        code = (body.get("code") or {}).get("code")
        spans = [s for s in body.get("spans", []) if s.get("is_primary")]
        if code in LINTS and spans and not spans[0]["file_name"].endswith("_gen.rs"):
            # *_gen.rs mirror the Go msgp generator output (long straight-line bodies by design).
            counts[f"{module_of(spans[0]['file_name'])}|{code}"] += 1
    return counts


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("clippy_json")
    ap.add_argument("--write-baseline", action="store_true")
    args = ap.parse_args()
    current = count(args.clippy_json)
    if args.write_baseline:
        BASELINE.write_text(json.dumps(dict(sorted(current.items())), indent=1) + "\n")
        print(f"baseline written: {sum(current.values())} violations in {len(current)} module/lint pairs")
        return 0
    base = json.loads(BASELINE.read_text())
    worse = {k: (base.get(k, 0), v) for k, v in current.items() if v > base.get(k, 0)}
    for key, (was, now) in sorted(worse.items()):
        print(f"REGRESSION {key}: {was} -> {now}")
    better = sum(base.get(k, 0) - current.get(k, 0) for k in base if current.get(k, 0) < base[k])
    print(f"total {sum(current.values())} (baseline {sum(base.values())}); improved by {better}")
    return 1 if worse else 0


if __name__ == "__main__":
    sys.exit(main())
