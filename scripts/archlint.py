#!/usr/bin/env python3
"""archlint - module-graph architecture linter for the `s3lite` crate (DOS-78, M0.2).

Reads the frozen architecture map `arch/modules.toml` (module identities -> crate -> zone,
closed allowed-edge list, context layer maps), scans `src/**/*.rs`, builds the module
dependency graph and reports every edge the map does not allow.  Python 3.9, standard
library only.

USAGE
    python scripts/archlint.py                               # report, exit 1 on any violation
    python scripts/archlint.py --baseline arch/baseline.json # ratchet: fail only on NEW violations
                                                             #   or on a count increase per module pair
    python scripts/archlint.py --write-baseline [--baseline FILE]   # (re)write the baseline, exit 0
    options: --root DIR  --modules FILE  --top N  --json  --list-unmapped-ok  -q
    python scripts/archlint.py --cargo [--metadata FILE]     # crate-graph mode (see CARGO MODE)

EXIT CODES   0 clean / no regression   1 violations (new ones when --baseline)   2 map or scan error
             (unmapped file, malformed modules.toml, layer entry naming an unknown module)

HOW THE GRAPH IS BUILT
  * A file's module identity is the LONGEST declared identity (modules.toml) that is a prefix of
    its module path (src/cmd/foo/part_01_x.rs -> cmd::foo::part_01_x -> `cmd::foo`).  Glob seams
    (`meta.exact`: `cmd`, `internal`, `vendor`, `pkg`, `internal::bucket`) match only their own
    mod.rs; a file that reaches nothing else is an `unmapped` error, so the map stays frozen.
  * Comments and string/char literals are blanked first.  Then (a) every `use` statement is
    expanded as a use-tree (`{a, b::{c, d}}`, `self`, `as`, `*`) and (b) every remaining
    `crate::a::b` / `super::..::a` path in code is collected.  Each path is made absolute
    (`super` is resolved against the file's own module path), mapped to an identity by
    longest-prefix match, and counted as one reference of the edge  from-identity -> to-identity.
    Edges inside one identity are ignored.
  * Edge verdicts: `allowed`; `shim_use` (target is a shim: allowed but FLAGGED and ratcheted);
    `shim_out` (source is a shim: waived); or a violation of kind `zone` (target zone not in
    may_depend_on, or a same_crate_only zone crossed between crates), `crate` (domain crates
    out of order, [crate_edges]) or `layer` (Presentation->Validation->Logic->Persistence
    direction inside one context, [layer_edges]).
  * Baseline keys: `kind:from->to` -> reference count (violations) and `from->shim-crate` ->
    count (shim use).  A key absent from the baseline, or whose count grew, is a regression.

CARGO MODE (--cargo)
  Checks the workspace crate edges instead of module paths.  Input: `cargo metadata --format-version 1
  --no-deps` (captured JSON via --metadata FILE, else run with the host cargo, else via scripts/dk.sh).
  Rules come from the `[cargo]` / `[cargo.ranks]` tables of arch/modules.toml (spec "Workspace split
  plan" section 4): a crate may depend only on crates of a LOWER rank; inside one rank only on crates
  listed BEFORE it; ranks named in `no_lateral` (application, inbound) allow no same-rank edge at all;
  `dev_only` crates (s3lite-testkit) may be used only as dev-dependencies.  A workspace member that is
  neither ranked nor dev_only is an error (register every new crate).  Exit 0 clean, 1 violations, 2 bad
  rules/metadata.  External (non-workspace) dependencies are ignored.

KNOWN BLIND SPOTS (first version - read before trusting a zero)
  1. Glob imports inside a Go-package module.  Ported files are Go-package namespaces: every file
     of `cmd` does `use super::super::*;` / `use super::*;` and `cmd/mod.rs` glob re-exports every
     file.  Names that arrive through such a glob are NOT attributed to their defining module:
     a dependency that exists only through `use super::*` leaves no edge.  The edges found are
     therefore a LOWER BOUND, biased towards explicit `crate::...` imports.  The number of
     glob statements that land on a seam is reported as `seam_globs` so the gap is visible.
     (Partial mitigation: an explicit path whose last known prefix is a seam, e.g.
     `crate::cmd::GlobalContext`, is resolved through a symbol index of `pub` items when the
     name has a unique definer; otherwise it is counted as `unattributed`, not as an edge.)
  2. `crate::prelude::*` is a shim seam that re-exports vendor/crypto/store/logger/hash items into
     every file; what a file takes from the prelude is not attributed to the real definer.
  3. Paths written as bare names after an earlier `use` (`use crate::admin_types; ... admin_types::Foo`) count
     once (the `use`), not per use site; weights are reference counts of `crate::`/`super::` paths,
     not call sites.  Macro-generated paths, `$crate::`, and inline `mod x { use super::*; }` blocks
     (their `super` is taken as the file module) are not modelled.
  4. Name-level declared-interface rules ([interfaces.*]) are registry data in v1: archlint checks
     that registry contexts exist but does not yet verify which item names cross a boundary.
"""
import argparse
import bisect
import collections
import json
import os
import re
import sys

# ----------------------------------------------------------------------------- TOML (3.9: no tomllib)


def _mini_toml(text):
    """Parse the TOML subset used by modules.toml: [a.b] tables, key = "str" | int | bool | [..]."""
    root = {}
    cur = root
    lines = text.split("\n")
    i = 0

    def strip_comment(s):
        out, q, esc = [], False, False
        for ch in s:
            if q:
                out.append(ch)
                if esc:
                    esc = False
                elif ch == "\\":
                    esc = True
                elif ch == '"':
                    q = False
            else:
                if ch == "#":
                    break
                if ch == '"':
                    q = True
                out.append(ch)
        return "".join(out)

    def parse_value(s):
        s = s.strip()
        if s.startswith("["):
            items, j = [], 1
            while j < len(s):
                c = s[j]
                if c in " \t\n,":
                    j += 1
                elif c == "]":
                    break
                else:
                    v, j = parse_scalar(s, j)
                    items.append(v)
            return items
        return parse_scalar(s, 0)[0]

    def parse_scalar(s, j):
        if s[j] == '"':
            k, buf = j + 1, []
            while s[k] != '"':
                if s[k] == "\\":
                    k += 1
                    buf.append({"n": "\n", "t": "\t", '"': '"', "\\": "\\"}.get(s[k], s[k]))
                else:
                    buf.append(s[k])
                k += 1
            return "".join(buf), k + 1
        k = j
        while k < len(s) and s[k] not in ",] \t\n":
            k += 1
        tok = s[j:k]
        if tok == "true":
            return True, k
        if tok == "false":
            return False, k
        return int(tok), k

    def balanced(s):
        depth, q, esc = 0, False, False
        for ch in s:
            if q:
                if esc:
                    esc = False
                elif ch == "\\":
                    esc = True
                elif ch == '"':
                    q = False
            elif ch == '"':
                q = True
            elif ch == "[":
                depth += 1
            elif ch == "]":
                depth -= 1
        return depth <= 0

    while i < len(lines):
        line = strip_comment(lines[i]).strip()
        i += 1
        if not line:
            continue
        if line.startswith("["):
            cur = root
            for seg in line.strip("[] ").split("."):
                seg = seg.strip().strip('"')
                cur = cur.setdefault(seg, {})
            continue
        key, _, val = line.partition("=")
        key = key.strip().strip('"')
        val = val.strip()
        while not balanced(val):
            val += "\n" + strip_comment(lines[i])
            i += 1
        cur[key] = parse_value(val)
    return root


def load_toml(path):
    with open(path, encoding="utf-8") as f:
        text = f.read()
    try:
        import tomllib  # Python 3.11+
        return tomllib.loads(text)
    except ImportError:
        return _mini_toml(text)


# ----------------------------------------------------------------------------- model


class Model:
    def __init__(self, cfg):
        self.cfg = cfg
        self.exact = set(cfg.get("meta", {}).get("exact", []))
        self.zones = cfg["zones"]
        self.crate_zone = {}
        self.module_crate = {}
        self.errors = []
        for cname, c in cfg["crates"].items():
            self.crate_zone[cname] = c["zone"]
            if c["zone"] not in self.zones:
                self.errors.append("crate %s: unknown zone %s" % (cname, c["zone"]))
            for m in c["modules"]:
                if m in self.module_crate:
                    self.errors.append("module %s declared in %s and %s" % (m, self.module_crate[m], cname))
                self.module_crate[m] = cname
        self.module_zone = {m: self.crate_zone[c] for m, c in self.module_crate.items()}
        for m in self.exact:
            if m not in self.module_crate:
                self.errors.append("meta.exact lists undeclared module %s" % m)
        # contexts / layers
        self.layer = {}
        self.context = {}
        for ctx, c in cfg.get("contexts", {}).items():
            ctx_crates = set(c["crates"])
            for cr in ctx_crates:
                if cr not in self.crate_zone:
                    self.errors.append("context %s: unknown crate %s" % (ctx, cr))
            for ly in ("presentation", "validation", "logic", "persistence"):
                for m in c.get(ly, []):
                    if m not in self.module_crate:
                        self.errors.append("context %s.%s: unknown module %s" % (ctx, ly, m))
                    elif self.module_crate[m] not in ctx_crates:
                        self.errors.append("context %s.%s: module %s belongs to crate %s outside the context"
                                           % (ctx, ly, m, self.module_crate[m]))
                    else:
                        self.layer[m] = ly
                        self.context[m] = ctx
        for ctx in cfg.get("interfaces", {}):
            if ctx not in cfg.get("contexts", {}):
                self.errors.append("interfaces.%s: no such context" % ctx)
        self.layer_edges = cfg.get("layer_edges", {})
        self.crate_edges = cfg.get("crate_edges", {})
        # real workspace crates: `cargo = "<crate>"` on a [crates.*] entry and the [cargo.owns] table must name ranked
        # crates (and owns lists must name declared modules), so a rename or a typo cannot go unnoticed
        ranked = set()
        for names in (cfg.get("cargo", {}).get("ranks") or {}).values():
            ranked.update(names)
        ranked.update(cfg.get("cargo", {}).get("dev_only", []))
        if ranked:
            for cname, c in cfg["crates"].items():
                if "cargo" in c and c["cargo"] not in ranked:
                    self.errors.append("crate %s: cargo = %s is not a ranked workspace crate" % (cname, c["cargo"]))
            for rc, mods in (cfg.get("cargo", {}).get("owns") or {}).items():
                if rc not in ranked:
                    self.errors.append("cargo.owns.%s: not a ranked workspace crate" % rc)
                for m in mods:
                    if m not in self.module_crate:
                        self.errors.append("cargo.owns.%s: undeclared module %s" % (rc, m))

    def identity(self, path):
        """Longest declared identity that is a prefix of `path` (tuple of segments); exact seams
        match only themselves.  None if nothing matches."""
        for k in range(len(path), 0, -1):
            cand = "::".join(path[:k])
            if cand in self.module_crate:
                if cand in self.exact and k < len(path):
                    continue
                return cand
        return None

    def seam_prefix(self, path):
        """Longest exact seam that is a proper prefix of path, or None."""
        for k in range(len(path) - 1, 0, -1):
            cand = "::".join(path[:k])
            if cand in self.exact:
                return k
        return None

    def parent_layer_key(self, m):
        return m[:-4] if m.endswith("_gen") else m


# ----------------------------------------------------------------------------- source scanning

_STRIP = re.compile(
    r"//[^\n]*"                              # line comment
    r"|/\*.*?\*/"                            # block comment (non-nested approximation)
    r'|b?r(#*)".*?"\1'                       # raw string
    r'|b?"(?:\\.|[^"\\])*"'                  # string
    r"|b?'(?:\\(?:u\{[0-9a-fA-F_]+\}|x[0-9a-fA-F]{2}|.)|[^\\'\n])'",  # char literal (not a lifetime)
    re.S,
)
_BLANK = re.compile(r"[^\n]")


def strip_source(text):
    return _STRIP.sub(lambda m: _BLANK.sub(" ", m.group(0)), text)


_USE = re.compile(r"(?<![A-Za-z0-9_])use\s+([^;{}]*(?:\{[^;]*\})?[^;]*);")
_PATH = re.compile(r"(?<![A-Za-z0-9_:$])(crate|super)((?:::[A-Za-z_][A-Za-z0-9_]*)+)")
_ITEM = re.compile(
    r"\bpub(?:\([^)]*\))?\s+(?:async\s+|unsafe\s+|const\s+|extern\s+\"[^\"]*\"\s+)*"
    r"(?:struct|enum|trait|fn|type|static|const|union)\s+([A-Za-z_][A-Za-z0-9_]*)"
)
_MACRO = re.compile(r"\bmacro_rules!\s*([A-Za-z_][A-Za-z0-9_]*)")
_TOK = re.compile(r"::|\{|\}|,|\*|[A-Za-z_][A-Za-z0-9_]*")


def expand_use(tree):
    """Expand a use-tree into [(segments, is_glob)]."""
    toks = _TOK.findall(tree)
    pos = 0
    out = []

    def parse(prefix):
        nonlocal pos
        segs = list(prefix)
        while pos < len(toks):
            t = toks[pos]
            if t == "::":
                pos += 1
            elif t == "{":
                pos += 1
                while pos < len(toks) and toks[pos] != "}":
                    if toks[pos] == ",":
                        pos += 1
                        continue
                    parse(segs)
                pos += 1  # '}'
                return
            elif t == "*":
                pos += 1
                out.append((segs, True))
                return
            elif t in ("}", ","):
                break
            elif t == "as":
                pos += 2  # alias name
                break
            else:
                pos += 1
                segs.append(t)
        if len(segs) > 1 and segs[-1] == "self":
            segs = segs[:-1]
        if segs:
            out.append((segs, False))

    while pos < len(toks):
        if toks[pos] in (",", "}"):
            pos += 1
            continue
        parse([])
    return out


def file_modpath(rel):
    """rel path under src/ -> (module path list). mod.rs -> directory module; lib/main/prelude as is."""
    parts = rel.replace("\\", "/").split("/")
    last = parts[-1][:-3]
    if last == "mod":
        return parts[:-1]
    return parts[:-1] + [last]


def abs_path(tokens, base):
    """tokens: full path segments starting at crate/super/self.  Returns absolute list or None."""
    head = tokens[0]
    if head == "crate":
        return tokens[1:]
    if head == "self":
        return None  # same module, never leaves the identity
    if head == "super":
        n = 0
        while n < len(tokens) and tokens[n] == "super":
            n += 1
        if n > len(base):
            return None
        return base[: len(base) - n] + tokens[n:]
    return None


class Scanner:
    def __init__(self, model, root):
        self.m = model
        self.root = root
        self.src = os.path.join(root, "src")
        self.edges = collections.Counter()           # (from, to) -> refs
        self.samples = collections.defaultdict(list)  # (from, to) -> [(file, line)]
        self.unmapped = []
        self.file_count = collections.Counter()      # identity -> files
        self.seam_globs = 0
        self.seam_glob_files = set()
        self.unattributed = 0
        self.unattributed_sample = collections.Counter()
        self.symbols = collections.defaultdict(set)  # name -> {identity}
        self.files = []

    def run(self):
        paths = []
        for d, _, fs in os.walk(self.src):
            for f in fs:
                if f.endswith(".rs"):
                    paths.append(os.path.join(d, f))
        paths.sort()
        loaded = []
        for p in paths:
            rel = os.path.relpath(p, self.src).replace("\\", "/")
            base = file_modpath(rel)
            ident = self.m.identity(base)
            if ident is None:
                self.unmapped.append(rel)
                continue
            with open(p, encoding="utf-8", errors="replace") as fh:
                raw = fh.read()
            self.file_count[ident] += 1
            for mm in _ITEM.finditer(raw):
                self.symbols[mm.group(1)].add(ident)
            for mm in _MACRO.finditer(raw):
                self.symbols[mm.group(1)].add(ident)
            loaded.append((rel, base, ident, raw))
        for rel, base, ident, raw in loaded:
            self.files.append(rel)
            self.scan_file(rel, base, ident, raw)

    # -- one file
    def scan_file(self, rel, base, ident, raw):
        text = strip_source(raw)
        starts = [0]
        for mm in re.finditer("\n", text):
            starts.append(mm.end())

        def line_of(off):
            return bisect.bisect_right(starts, off)

        chars = list(text)
        for mu in _USE.finditer(text):
            for segs, glob in expand_use(mu.group(1)):
                if not segs:
                    continue
                self.add_ref(rel, ident, base, segs, glob, line_of(mu.start()))
            for k in range(mu.start(), mu.end()):
                if chars[k] != "\n":
                    chars[k] = " "
        rest = "".join(chars)
        for mp in _PATH.finditer(rest):
            segs = [mp.group(1)] + [s for s in mp.group(2).split("::") if s]
            self.add_ref(rel, ident, base, segs, False, line_of(mp.start()))

    def add_ref(self, rel, ident, base, segs, glob, line):
        if segs[0] not in ("crate", "super", "self"):
            return
        absp = abs_path(segs, base)
        if not absp:
            return
        target = self.m.identity(tuple(absp))
        if target is None:
            # explicit path whose longest known prefix is a glob seam, e.g. crate::cmd::GlobalContext:
            # resolve the name through the symbol index when it has a unique definer.
            sp = self.m.seam_prefix(absp)
            if sp is not None and not glob:
                cands = {c for c in self.symbols.get(absp[sp], set()) if self.same_pkg(c, absp[:sp])}
                if len(cands) == 1:
                    target = next(iter(cands))
            if target is None:
                self.unattributed += 1
                self.unattributed_sample["::".join(absp[: (sp or 0) + 1])] += 1
                return
        elif target in self.m.exact and len(absp) <= len(target.split("::")):
            # the path ends exactly at a seam: `use super::super::*;` / `use crate::cmd::*;`
            if glob:
                self.seam_globs += 1
                self.seam_glob_files.add(rel)
            return
        if target == ident:
            return
        key = (ident, target)
        self.edges[key] += 1
        if len(self.samples[key]) < 3:
            self.samples[key].append((rel, line))

    def same_pkg(self, cand, seam_path):
        pre = "::".join(seam_path)
        return cand == pre or cand.startswith(pre + "::")


# ----------------------------------------------------------------------------- judging


def judge(model, scan):
    """Return (violations, shim_use, tallies). violations: key 'kind:from->to' -> (refs, zonepair)."""
    viol = {}
    shim_use = collections.Counter()
    tally = collections.Counter()
    pair_rows = collections.defaultdict(lambda: [0, 0])  # zonepair -> [module pairs, refs]
    for (f, t), refs in sorted(scan.edges.items()):
        fz, tz = model.module_zone[f], model.module_zone[t]
        fc, tc = model.module_crate[f], model.module_crate[t]
        tally["edges"] += 1
        tally["refs"] += refs
        if tz == "shim":
            shim_use["%s->%s" % (f, tc)] += refs
            tally["shim_use_edges"] += 1
            tally["shim_use_refs"] += refs
            continue
        if fz == "shim":
            tally["shim_out_edges"] += 1
            tally["shim_out_refs"] += refs
            continue
        zone = model.zones[fz]
        bad = False
        if tz not in zone["may_depend_on"]:
            bad = True
        elif tz in zone.get("same_crate_only", []) and fc != tc:
            bad = True
        if bad:
            viol["zone:%s->%s" % (f, t)] = (refs, "%s->%s" % (fz, tz))
            pr = pair_rows["%s->%s" % (fz, tz)]
            pr[0] += 1
            pr[1] += refs
            tally["zone_viol_edges"] += 1
            tally["zone_viol_refs"] += refs
        elif fc != tc and fc in model.crate_edges and fz == "domain" and tz == "domain" and tc not in model.crate_edges[fc]:
            viol["crate:%s->%s" % (f, t)] = (refs, "%s->%s [crate order]" % (fc, tc))
            pr = pair_rows["domain->domain [crate order]"]
            pr[0] += 1
            pr[1] += refs
            tally["crate_viol_edges"] += 1
            tally["crate_viol_refs"] += refs
        # layer rule (independent of the zone verdict)
        fk, tk = model.parent_layer_key(f), model.parent_layer_key(t)
        if fk in model.layer and tk in model.layer and model.context[fk] == model.context[tk]:
            fl, tl = model.layer[fk], model.layer[tk]
            if tl not in model.layer_edges.get(fl, []):
                viol["layer:%s->%s" % (f, t)] = (refs, "%s: %s->%s" % (model.context[fk], fl, tl))
                pr = pair_rows["layer %s->%s" % (fl, tl)]
                pr[0] += 1
                pr[1] += refs
                tally["layer_viol_edges"] += 1
                tally["layer_viol_refs"] += refs
    return viol, shim_use, tally, pair_rows


def compare(base, cur, label):
    new, grew, fixed = [], [], []
    for k, v in cur.items():
        if k not in base:
            new.append((k, v))
        elif v > base[k]:
            grew.append((k, base[k], v))
    for k, v in base.items():
        if k not in cur or cur[k] < v:
            fixed.append((k, v, cur.get(k, 0)))
    return new, grew, fixed


# ----------------------------------------------------------------------------- main


# ----------------------------------------------------------------------------- cargo crate-graph mode

_RANK_KEY = re.compile(r"^R(\d+)$")
CargoRules = collections.namedtuple("CargoRules", "pos no_lateral dev_only")


def cargo_rules(cfg):
    """Build CargoRules from the `[cargo]` tables; `pos` maps crate -> (rank, index within the rank)."""
    sec = cfg.get("cargo") or {}
    pos = {}
    for key, names in (sec.get("ranks") or {}).items():
        m = _RANK_KEY.match(key)
        if not m:
            raise ValueError("cargo.ranks: bad rank key %r (want R0..R9)" % key)
        for idx, name in enumerate(names):
            if name in pos:
                raise ValueError("cargo.ranks: crate %s listed twice" % name)
            pos[name] = (int(m.group(1)), idx)
    if not pos:
        raise ValueError("arch/modules.toml has no [cargo.ranks] table")
    lateral = set()
    for key in sec.get("no_lateral", []):
        m = _RANK_KEY.match(key)
        if not m:
            raise ValueError("cargo.no_lateral: bad rank key %r" % key)
        lateral.add(int(m.group(1)))
    return CargoRules(pos, lateral, set(sec.get("dev_only", [])))


def cargo_edges(meta):
    """(members, edges): workspace member names and the sorted unique (from, to, kind) edges between them;
    kind is "normal", "dev" or "build"."""
    pkgs = meta["packages"]
    members = set(p["name"] for p in pkgs)
    edges = set()
    for p in pkgs:
        for d in p.get("dependencies", []):
            if d["name"] in members and d["name"] != p["name"]:
                edges.add((p["name"], d["name"], d.get("kind") or "normal"))
    return members, sorted(edges)


def _edge_problem(rules, frm, to, kind):
    """Why the edge frm -> to is not allowed, or None."""
    if frm in rules.dev_only:
        return None
    if to in rules.dev_only:
        return None if kind == "dev" else "dev-only crate used as a %s dependency" % kind
    (rf, xf), (rt, xt) = rules.pos[frm], rules.pos[to]
    if rt > rf:
        return "upward edge R%d -> R%d" % (rf, rt)
    if rt == rf and rf in rules.no_lateral:
        return "lateral edge inside R%d (contexts never depend on each other)" % rf
    if rt == rf and xt >= xf:
        return "same-rank edge R%d against the listed order" % rf
    return None


def cargo_judge(rules, members, edges):
    """Violation strings for unranked members and disallowed edges (empty list == clean)."""
    out = []
    for name in sorted(members):
        if name not in rules.pos and name not in rules.dev_only:
            out.append("crate %s is not ranked: add it to [cargo.ranks] in arch/modules.toml" % name)
    for frm, to, kind in edges:
        known = all(c in rules.pos or c in rules.dev_only for c in (frm, to))
        why = _edge_problem(rules, frm, to, kind) if known else None
        if why:
            out.append("%s -> %s (%s): %s" % (frm, to, kind, why))
    return out


def cargo_metadata(root, path=None):
    """Parsed `cargo metadata --no-deps`: from FILE, else the host cargo, else scripts/dk.sh."""
    import shutil
    import subprocess
    if path:
        with open(path, encoding="utf-8") as f:
            return json.load(f)
    args = ["cargo", "metadata", "--format-version", "1", "--no-deps"]
    if not shutil.which("cargo"):
        args = ["bash", os.path.join(root, "scripts", "dk.sh")] + args
    res = subprocess.run(args, cwd=root, capture_output=True, text=True)
    if res.returncode != 0:
        raise ValueError("cargo metadata failed: " + res.stderr.strip()[-400:])
    return json.loads(res.stdout)


def cargo_main(a):
    """Entry of --cargo; returns the exit code."""
    try:
        cfg = load_toml(a.modules or os.path.join(a.root, "arch", "modules.toml"))
        rules = cargo_rules(cfg)
        members, edges = cargo_edges(cargo_metadata(a.root, a.metadata))
    except (ValueError, OSError, KeyError) as e:
        print("archlint --cargo: %s" % e, file=sys.stderr)
        return 2
    bad = cargo_judge(rules, members, edges)
    for line in bad:
        print("cargo violation: " + line)
    if not bad and not a.quiet:
        print("archlint --cargo OK: %d crates, %d edges" % (len(members), len(edges)))
    return 1 if bad else 0


def main(argv=None):
    ap = argparse.ArgumentParser(description="module-graph architecture linter (see module docstring)")
    here = os.path.dirname(os.path.abspath(__file__))
    ap.add_argument("--root", default=os.path.dirname(here), help="repo root (contains src/ and arch/)")
    ap.add_argument("--modules", default=None, help="path to modules.toml (default <root>/arch/modules.toml)")
    ap.add_argument("--baseline", default=None, help="baseline JSON for ratchet mode")
    ap.add_argument("--write-baseline", action="store_true", help="write current state to --baseline (default arch/baseline.json)")
    ap.add_argument("--top", type=int, default=15, help="show N largest violating pairs (default 15)")
    ap.add_argument("--json", action="store_true", help="print the summary as JSON")
    ap.add_argument("-q", "--quiet", action="store_true", help="only print regressions / errors")
    ap.add_argument("--cargo", action="store_true", help="check workspace crate edges from cargo metadata (CARGO MODE)")
    ap.add_argument("--metadata", default=None, help="with --cargo: pre-captured `cargo metadata --no-deps` JSON")
    a = ap.parse_args(argv)
    if a.cargo:
        return cargo_main(a)

    modules_path = a.modules or os.path.join(a.root, "arch", "modules.toml")
    cfg = load_toml(modules_path)
    model = Model(cfg)
    if model.errors:
        for e in model.errors:
            print("modules.toml error: " + e, file=sys.stderr)
        return 2
    scan = Scanner(model, a.root)
    scan.run()
    if scan.unmapped:
        print("UNMAPPED files (add their top-level stem to arch/modules.toml):", file=sys.stderr)
        for r in scan.unmapped[:50]:
            print("  src/" + r, file=sys.stderr)
        if len(scan.unmapped) > 50:
            print("  ... %d more" % (len(scan.unmapped) - 50), file=sys.stderr)
        return 2

    viol, shim_use, tally, pair_rows = judge(model, scan)
    used_modules = set()
    for f, t in scan.edges:
        used_modules.add(f)
        used_modules.add(t)
    empty = sorted(m for m in model.module_crate if scan.file_count.get(m, 0) == 0)

    summary = {
        "modules_declared": len(model.module_crate),
        "modules_with_files": len(model.module_crate) - len(empty),
        "modules_in_graph": len(used_modules),
        "files_scanned": len(scan.files),
        "edges": tally["edges"],
        "references": tally["refs"],
        "violating_pairs": len(viol),
        "violating_refs": sum(v[0] for v in viol.values()),
        "by_kind": {k: sum(1 for x in viol if x.startswith(k + ":")) for k in ("zone", "crate", "layer")},
        "by_zone_pair": {k: {"pairs": v[0], "refs": v[1]} for k, v in sorted(pair_rows.items(), key=lambda kv: -kv[1][0])},
        "shim_use": {"edges": tally["shim_use_edges"], "refs": tally["shim_use_refs"], "keys": len(shim_use)},
        "shim_out": {"edges": tally["shim_out_edges"], "refs": tally["shim_out_refs"]},
        "blind_spot": {"seam_globs": scan.seam_globs, "files_with_seam_glob": len(scan.seam_glob_files),
                       "unattributed_refs": scan.unattributed},
    }

    baseline_path = a.baseline
    if a.write_baseline:
        baseline_path = baseline_path or os.path.join(a.root, "arch", "baseline.json")
        data = {
            "schema": "archlint-baseline/1",
            "note": "ratchet: violations may only shrink; regenerate with scripts/archlint.py --write-baseline after fixing",
            "summary": summary,
            "violations": {k: v[0] for k, v in sorted(viol.items())},
            "shim_use": dict(sorted(shim_use.items())),
        }
        os.makedirs(os.path.dirname(os.path.abspath(baseline_path)), exist_ok=True)
        with open(baseline_path, "w", encoding="utf-8", newline="\n") as f:
            json.dump(data, f, indent=1, sort_keys=False)
            f.write("\n")
        print("baseline written: %s (%d violation pairs, %d shim-use keys)" % (baseline_path, len(viol), len(shim_use)))

    if a.json:
        print(json.dumps(summary, indent=1))
    elif not a.quiet:
        print_report(model, scan, summary, viol, empty, a.top)

    rc = 0
    if a.write_baseline:
        return 0
    if baseline_path:
        with open(baseline_path, encoding="utf-8") as f:
            base = json.load(f)
        vb = base.get("violations", {})
        sb = base.get("shim_use", {})
        new, grew, fixed = compare(vb, {k: v[0] for k, v in viol.items()}, "violations")
        snew, sgrew, sfixed = compare(sb, dict(shim_use), "shim")
        if new or grew or snew or sgrew:
            rc = 1
            print("\nREGRESSIONS against %s:" % baseline_path)
            for k, v in new[:100]:
                print("  NEW        %s  (%d refs)" % (k, v))
            for k, b, c in grew[:100]:
                print("  INCREASED  %s  %d -> %d" % (k, b, c))
            for k, v in snew[:100]:
                print("  NEW SHIM USE  %s  (%d refs)" % (k, v))
            for k, b, c in sgrew[:100]:
                print("  SHIM USE INCREASED  %s  %d -> %d" % (k, b, c))
            tot = len(new) + len(grew) + len(snew) + len(sgrew)
            print("  %d regression(s)" % tot)
        else:
            print("\nOK: no new violations and no count increases vs %s" % baseline_path)
        if fixed or sfixed:
            print("(%d violation pair(s) and %d shim key(s) shrank or vanished; run --write-baseline to ratchet down)"
                  % (len(fixed), len(sfixed)))
    elif viol:
        rc = 1
    return rc


def print_report(model, scan, s, viol, empty, top):
    print("archlint: %d declared modules (%d with files, %d in the graph), %d files"
          % (s["modules_declared"], s["modules_with_files"], s["modules_in_graph"], s["files_scanned"]))
    print("edges: %d module pairs, %d references" % (s["edges"], s["references"]))
    print("violations: %d pairs / %d refs   (zone %d, crate %d, layer %d)"
          % (s["violating_pairs"], s["violating_refs"], s["by_kind"]["zone"], s["by_kind"]["crate"], s["by_kind"]["layer"]))
    print("flagged shim use: %d module pairs / %d refs (%d from->shim-crate keys); shim-outgoing waived: %d pairs"
          % (s["shim_use"]["edges"], s["shim_use"]["refs"], s["shim_use"]["keys"], s["shim_out"]["edges"]))
    print("blind spot: %d glob imports land on a seam in %d files; %d explicit paths unattributed"
          % (s["blind_spot"]["seam_globs"], s["blind_spot"]["files_with_seam_glob"], s["blind_spot"]["unattributed_refs"]))
    print("\nviolations per zone pair (module pairs / refs):")
    for k, v in s["by_zone_pair"].items():
        print("  %-38s %5d  %6d" % (k, v["pairs"], v["refs"]))
    if top:
        print("\ntop %d violating pairs by refs:" % top)
        rows = sorted(viol.items(), key=lambda kv: -kv[1][0])[:top]
        for k, (refs, zp) in rows:
            kind, _, pair = k.partition(":")
            f, _, t = pair.partition("->")
            smp = scan.samples.get((f, t), [])
            where = (" e.g. src/%s:%d" % smp[0]) if smp else ""
            print("  %5d  %-5s %s%s" % (refs, kind, pair.replace("->", " -> "), where))
    if empty and not os.environ.get("ARCHLINT_QUIET_EMPTY"):
        print("\nnote: %d declared module(s) have no file (fine for seams/targets not yet created): %s"
              % (len(empty), ", ".join(empty[:8]) + (" ..." if len(empty) > 8 else "")))


if __name__ == "__main__":
    sys.exit(main())
