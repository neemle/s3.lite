#!/usr/bin/env python3
"""Ratchet for the rulebook-301 clippy limits and the naming lints (spec e33e3ca3).

Reads the JSON that `cargo clippy --message-format=json` prints (one object per line) and counts
violations per (module, lint) for the four limit lints and the two naming lints. In ratchet mode it fails when any count
rises above arch/clippy_baseline.json or a new (module, lint) pair appears.

    scripts/dk.sh cargo clippy --workspace --all-targets --message-format=json -- -A clippy::all \
        -W clippy::too_many_arguments -W clippy::cognitive_complexity \
        -W clippy::too_many_lines -W clippy::excessive_nesting -W clippy::min_ident_chars \
        -W clippy::many_single_char_names > .check/clippy.json
    python scripts/clippy_ratchet.py .check/clippy.json            # check against baseline
    python scripts/clippy_ratchet.py .check/clippy.json --write-baseline

Keys are `<path prefix>|<lint>`: `src/cmd/<stem>` for the root package, `crates/<name>/src/<a>/<b>` for a workspace
crate.  One diagnostic is counted once even when `--all-targets` reports it for both the library and its test build.
`--write-baseline` refuses to write a total above the current baseline (the ratchet only moves down) and prints
baseline vs now per crate.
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
    # naming rule (spec e33e3ca3): single letter identifiers outside clippy.toml `allowed-idents-below-min-chars`, and scopes with many of them
    "clippy::min_ident_chars",
    "clippy::many_single_char_names",
    # rustc lint (baseline 0): an un-awaited future or an ignored Result is never acceptable, see tests/lint_must_use.rs.
    "unused_must_use",
)
BASELINE = pathlib.Path(__file__).resolve().parent.parent / "arch" / "clippy_baseline.json"


def module_of(path):
    """Ratchet key of a source file: the first two path components below `src/` (root package: `src/cmd/<stem>`), and
    for a workspace crate the same two components below its `src/` (`crates/<name>/src/<a>/<b>`), so a file that moved
    from `src/internal/logger/x.rs` into a crate keeps a comparable, equally fine-grained key.  Shorter paths are kept
    whole (`src/lib.rs`, `crates/s3lite-s3client/src/client.rs`, `tests/foo.rs`)."""
    parts = path.replace("\\", "/").split("/")
    depth = 5 if parts[0] == "crates" else 3
    return "/".join(parts[:depth]) if len(parts) > depth else "/".join(parts)


def is_test_file(path):
    """Diagnostics that are never counted: absolute paths are build output outside the tree (prost/tonic code in the cargo
    target directory, which no source edit can reach), and `tests/` directories below a `src/` directory
    (`crates/<name>/src/<a>/tests/*.rs`, out-of-line `#[cfg(test)]` modules; they belong to the module they test and
    are fixed with it).  Integration-test sources (`tests/*.rs`, `crates/<name>/tests/**`) ARE counted: the rulebook
    limits and the naming rule apply to them like to any other code (baseline: zero)."""
    parts = path.replace(chr(92), "/").split("/")
    return path.startswith("/") or ("src" in parts and "tests" in parts[:-1])


def crate_of(key):
    """Report grouping of a ratchet key: `crates/<name>` for a crate file, else the root package `s3lite`."""
    parts = key.split("|")[0].split("/")
    return "/".join(parts[:2]) if parts[0] == "crates" and len(parts) > 1 else "s3lite"


def count(json_path, stats=None):
    """{ratchet key: count}; `stats["excluded"]` receives the number of diagnostics skipped (see is_test_file)."""
    counts = collections.Counter()
    stats = stats if stats is not None else {}
    stats["excluded"] = 0
    seen = set()  # one diagnostic per (lint, file, position): `--all-targets` compiles a library twice (lib + lib test)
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
        if code in LINTS and spans and is_test_file(spans[0]["file_name"]):
            stats["excluded"] += 1
            continue
        if code in LINTS and spans and not spans[0]["file_name"].endswith("_gen.rs"):
            # *_gen.rs mirror the Go msgp generator output (long straight-line bodies by design).
            where = (code, spans[0]["file_name"], spans[0].get("line_start"), spans[0].get("column_start"))
            if where in seen:
                continue
            seen.add(where)
            counts[f"{module_of(spans[0]['file_name'])}|{code}"] += 1
    return counts


def by_crate(counts):
    out = collections.Counter()
    for key, n in counts.items():
        out[crate_of(key)] += n
    return out


def print_crate_table(base, current):
    b, c = by_crate(base), by_crate(current)
    print(f"{'crate':<26}{'baseline':>9}{'now':>7}")
    for name in sorted(set(b) | set(c)):
        print(f"{name:<26}{b.get(name, 0):>9}{c.get(name, 0):>7}")
    print(f"{'total':<26}{sum(base.values()):>9}{sum(current.values()):>7}")


def print_family_table(base, current):
    for lint in LINTS:
        was = sum(n for k, n in base.items() if k.endswith("|" + lint))
        now = sum(n for k, n in current.items() if k.endswith("|" + lint))
        print(f"  {lint:<32}{was:>6} -> {now:>6}")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("clippy_json")
    ap.add_argument("--write-baseline", action="store_true")
    ap.add_argument("--toolchain-rebase", metavar="REASON", help="with --write-baseline: allow a total above the baseline once, "
                    "because the clippy metric itself changed (toolchain bump); REASON names the toolchain change")
    args = ap.parse_args()
    stats = {}
    current = count(args.clippy_json, stats)
    if stats["excluded"]:
        print(f"({stats['excluded']} diagnostics in build output or out-of-line src/**/tests modules are not counted)")
    base = json.loads(BASELINE.read_text()) if BASELINE.exists() else {}
    if args.write_baseline:
        if base and sum(current.values()) > sum(base.values()) and not args.toolchain_rebase:
            print(f"REFUSED: new total {sum(current.values())} exceeds the baseline total {sum(base.values())}; the ratchet only moves down")
            print_crate_table(base, current)
            return 1
        BASELINE.write_text(json.dumps(dict(sorted(current.items())), indent=1) + chr(10))
        if args.toolchain_rebase:
            print(f"toolchain rebase ({args.toolchain_rebase}); per lint family, baseline -> now:")
            print_family_table(base, current)
        print(f"baseline written: {sum(current.values())} violations in {len(current)} module/lint pairs")
        print_crate_table(base, current)
        return 0
    worse = {k: (base.get(k, 0), v) for k, v in current.items() if v > base.get(k, 0)}
    for key, (was, now) in sorted(worse.items()):
        print(f"REGRESSION {key}: {was} -> {now}")
    better = sum(base.get(k, 0) - current.get(k, 0) for k in base if current.get(k, 0) < base[k])
    print(f"total {sum(current.values())} (baseline {sum(base.values())}); improved by {better}")
    return 1 if worse else 0


if __name__ == "__main__":
    sys.exit(main())
