#!/usr/bin/env python3
"""Shared helpers of the coverage tooling (DOS-78, rulebook 702.1): TOML subset loader, crate map, llvm-cov JSON.

Used by cov_ratchet.py and cov_slice.py.  Pure standard library, runs on the host (Python 3.9) and in silo-dev (3.11).
"""
import json
import os
import re

KINDS = ("lines", "functions", "regions", "branches")
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
COVERAGE_DIR = os.path.join(ROOT, "arch", "coverage")
CRATE_MAP = os.path.join(COVERAGE_DIR, "crate_map.toml")


# ----------------------------------------------------------------------------- TOML subset (3.9 has no tomllib)
def _split_top(text, sep=","):
    out, depth, cur, quote = [], 0, [], None
    i = 0
    while i < len(text):
        c = text[i]
        if quote:
            cur.append(c)
            if c == "\\" and quote == '"':
                i += 1
                cur.append(text[i])
            elif c == quote:
                quote = None
        elif c in "\"'":
            quote = c
            cur.append(c)
        elif c in "[{":
            depth += 1
            cur.append(c)
        elif c in "]}":
            depth -= 1
            cur.append(c)
        elif c == sep and depth == 0:
            out.append("".join(cur))
            cur = []
        else:
            cur.append(c)
        i += 1
    tail = "".join(cur)
    if tail.strip():
        out.append(tail)
    return out


def _parse_value(raw):
    raw = raw.strip()
    if raw.startswith('"'):
        return json.loads(raw)
    if raw.startswith("'"):
        return raw[1:-1]
    if raw in ("true", "false"):
        return raw == "true"
    if raw.startswith("["):
        return [_parse_value(x) for x in _split_top(raw[1:-1]) if x.strip()]
    if raw.startswith("{"):
        d = {}
        for part in _split_top(raw[1:-1]):
            k, _, v = part.partition("=")
            d[k.strip().strip('"')] = _parse_value(v)
        return d
    try:
        return int(raw.replace("_", ""))
    except ValueError:
        return float(raw)


def _strip_comment(line):
    quote = None
    for i, c in enumerate(line):
        if quote:
            if c == "\\" and quote == '"':
                continue
            if c == quote:
                quote = None
        elif c in "\"'":
            quote = c
        elif c == "#":
            return line[:i]
    return line


def mini_toml(text):
    """Tables [a.b], key = string | int | float | bool | [..] (may span lines) | {..}.  No array-of-tables."""
    root = {}
    cur = root
    lines = text.splitlines()
    i = 0
    while i < len(lines):
        line = _strip_comment(lines[i]).strip()
        i += 1
        if not line:
            continue
        if line.startswith("["):
            if line.startswith("[["):
                raise ValueError("array-of-tables is not supported: " + line)
            cur = root
            for part in line.strip("[] ").split("."):
                cur = cur.setdefault(part.strip().strip('"'), {})
            continue
        key, eq, val = line.partition("=")
        if not eq:
            raise ValueError("bad line: " + line)
        val = val.strip()
        while val.count("[") + val.count("{") > val.count("]") + val.count("}") and i < len(lines):
            val += " " + _strip_comment(lines[i]).strip()
            i += 1
        cur[key.strip().strip('"')] = _parse_value(val)
    return root


def load_toml(path):
    with open(path, encoding="utf-8") as f:
        text = f.read()
    try:
        import tomllib  # Python 3.11+

        return tomllib.loads(text)
    except ImportError:
        return mini_toml(text)


# ----------------------------------------------------------------------------- crate map
def norm_path(path, repo_root=None):
    """Repo-relative, forward-slash path.  /work/x (container) and absolute host paths are made relative."""
    p = path.replace("\\", "/")
    for prefix in ("/work/",):
        if p.startswith(prefix):
            return p[len(prefix):]
    if repo_root:
        r = repo_root.replace("\\", "/").rstrip("/") + "/"
        if p.lower().startswith(r.lower()):
            return p[len(r):]
    return p


class CrateMap:
    def __init__(self, cfg):
        self.fallback = cfg.get("meta", {}).get("fallback", "s3lite")
        self.crates = cfg.get("crates", {})
        self._stems = []  # (stem, is_glob, crate)
        for name, ent in self.crates.items():
            for stem in ent.get("paths", []):
                glob = stem.endswith("*")
                self._stems.append((stem.rstrip("*"), glob, name))
        self._stems.sort(key=lambda t: -len(t[0]))

    @classmethod
    def load(cls, path=CRATE_MAP):
        return cls(load_toml(path))

    def exempt_reason(self, crate):
        """The reason a crate is held out of the coverage gate (`coverage = "exempt"` in crate_map.toml), or None.

        An exempt crate has no baseline and no ratchet; the reason is mandatory so the exemption is never silent."""
        ent = self.crates.get(crate, {})
        if ent.get("coverage") != "exempt":
            return None
        reason = str(ent.get("reason", "")).strip()
        if not reason:
            raise ValueError("crate %s is coverage = \"exempt\" in the crate map without a reason" % crate)
        return reason

    def crate_of(self, rel):
        """Crate owning repo-relative path `rel`, or None for files outside src/ and crates/ (stubs, deps, tests)."""
        rel = rel.replace("\\", "/")
        m = re.match(r"crates/([^/]+)/", rel)
        if m:
            return m.group(1)
        if not rel.startswith("src/"):
            return None
        for stem, glob, name in self._stems:
            if glob:
                if rel.startswith(stem):
                    return name
            elif rel == stem or rel.startswith(stem + "/") or rel == stem + ".rs":
                return name
        return self.fallback

    def module_path(self, stem):
        """src/internal/disk -> ['internal', 'disk'] (a 'stem' is a source path without .rs)."""
        parts = stem.replace("\\", "/").rstrip("*").rstrip("/").split("/")
        if parts and parts[0] == "src":
            parts = parts[1:]
        if parts and parts[-1].endswith(".rs"):
            parts[-1] = parts[-1][:-3]
        return parts


# ----------------------------------------------------------------------------- llvm-cov export JSON
def _kind(d):
    if not d:
        return {"covered": 0, "total": 0}
    return {"covered": int(d.get("covered", 0)), "total": int(d.get("count", d.get("total", 0)))}


# Out-of-line unit-test modules: since the small-files cut a `x_tests.rs` file is a folder `x_tests/` of pieces; the report
# must not count them (cov_run.sh IGNORE has the same `_tests?/` alternative).
TEST_DIR = re.compile(r"(^|/)[^/]*_tests?/")


def read_export(path, repo_root=None):
    """-> {rel_path: {kind: {covered,total}}} from `llvm-cov export` / `cargo llvm-cov --json [--summary-only]`."""
    with open(path, encoding="utf-8") as f:
        doc = json.load(f)
    files = {}
    for block in doc.get("data", []):
        for ent in block.get("files", []):
            rel = norm_path(ent["filename"], repo_root)
            if TEST_DIR.search(rel):
                continue
            summary = ent.get("summary", {})
            files[rel] = {k: _kind(summary.get(k)) for k in KINDS}
    return files


def add_kind(a, b):
    return {"covered": a["covered"] + b["covered"], "total": a["total"] + b["total"]}


def aggregate(files, crate_map, crate, exempt=()):
    """Sum the per-file results of `crate`, skipping exempt path stems.  -> (totals, per_file)."""
    totals = {k: {"covered": 0, "total": 0} for k in KINDS}
    per_file = {}
    ex = [e.rstrip("/") for e in exempt]
    for rel, kinds in sorted(files.items()):
        if crate_map.crate_of(rel) != crate:
            continue
        if any(rel == e or rel.startswith(e + "/") for e in ex):
            continue
        per_file[rel] = kinds
        for k in KINDS:
            totals[k] = add_kind(totals[k], kinds[k])
    return totals, per_file


def percent(covered, total):
    return 100.0 if total == 0 else 100.0 * covered / total
