#!/usr/bin/env python3
"""Rewrite arch/coverage/<crate>.json of EVERY crate of one workspace-wide export (one parse, not one per crate).

    python scripts/cov_update_all.py .check/cov/all.json [--force] [--mode M] [--tool T]

The export comes from `cargo llvm-cov --workspace --branch --no-report` + `cargo llvm-cov report --branch -p <every crate> --json`
(all workspace tests count for every crate: integration tests of one crate exercise the code of the others).  Stale file
entries disappear because the per-file table is written from the measurement; `--force` is needed to lower a baseline.
"""
import argparse
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cov_lib  # noqa: E402
import cov_ratchet  # noqa: E402


def main(argv=None):
    ap = argparse.ArgumentParser()
    ap.add_argument("json")
    ap.add_argument("--force", action="store_true")
    ap.add_argument("--mode", default="pkg-workspace-tests")
    ap.add_argument("--tool", default="cargo-llvm-cov 0.9.1 --branch (workspace tests)")
    ap.add_argument("--crate", action="append")
    ap.add_argument("--repo-root", default=cov_lib.ROOT)
    args = ap.parse_args(argv)
    files = cov_lib.read_export(args.json, args.repo_root)
    original = cov_lib.read_export
    cov_lib.read_export = lambda path, repo_root=None: files  # parsed once
    try:
        cmap = cov_lib.CrateMap.load()
        crates = args.crate or sorted({c for c in (cmap.crate_of(f) for f in files) if c})
        status = 0
        for crate in crates:
            ns = argparse.Namespace(json=args.json, crate=crate, force=args.force, exempt=None, tool=args.tool, mode=args.mode,
                                    baseline_dir=cov_lib.COVERAGE_DIR, map=cov_lib.CRATE_MAP, repo_root=args.repo_root)
            import io
            buf = io.StringIO()
            rc = cov_ratchet.cmd_update(ns, out=buf)
            if rc:
                print(crate, buf.getvalue(), file=sys.stderr)
                status = rc
        return status
    finally:
        cov_lib.read_export = original


if __name__ == "__main__":
    sys.exit(main())
