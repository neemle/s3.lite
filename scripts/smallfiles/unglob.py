"""Expand glob imports (`use a::b::*;`) into explicit imports, workspace wide, without rustc.

For every module the tool computes what the glob target exports (index.py), intersects it with the identifiers the module
(and the test modules that `use super::*` of it) uses, and replaces the glob by `use <defining path>::{names};`.  Methods of
exported traits that are called count as a use of the trait.  The result over-approximates: the compiler's unused-import
warnings (applysugg.py / fixwarn.py in scripts/hubtools) take the rest away.

usage: unglob.py [--apply] [--crates a,b] [--keep-pub] [--report]
Kept on purpose: `use super::*` inside test modules, `pub use x::*` re-exports, globs of enums and of external crates.
"""
import os
import re
import sys
import collections

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from index import Index, Ent, read  # noqa: E402
from rsx import scan, parse_use, fmt_idents  # noqa: E402

REPO = os.environ.get("HUBS_REPO", os.getcwd()).replace(chr(92), "/")
LINE = 120
# globs of these crates' facades stay in their dependents: the process-state slice types are defined by macros and the slice
# accessors share names with private modules (DEBT of DOS-94)
SKIP_IMPORTERS = set(x for x in os.environ.get("SKIP_IMPORTERS", "s3lite-service-core").split(",") if x)
SKIP_DEPENDENTS = os.environ.get("SKIP_DEPENDENTS", "1") == "1"  # the crates above the core keep their imports (DEBT of DOS-94)
KEEP_TARGETS = set(x for x in os.environ.get("KEEP_TARGETS", "s3lite_service_core").split(",") if x)


def crate_deps(ix):
    out = {}
    for c in ix.crates:
        d = c.dir
        if d in out:
            continue
        toml = read(d + "/Cargo.toml")
        names = set()
        sec = None
        for line in toml.splitlines():
            s = line.strip()
            m = re.match(r"\[(.*)\]", s)
            if m:
                sec = m.group(1)
                mm = re.match(r"(?:.*\.)?(?:dev-|build-)?dependencies\.(.+)", sec)
                if mm:
                    names.add(mm.group(1).strip('"').replace("-", "_"))
                continue
            if sec and re.search(r"(^|\.)(dev-|build-)?dependencies$", sec):
                mm = re.match(r"([A-Za-z0-9_\-]+)\s*(=|\.)", s)
                if mm:
                    names.add(mm.group(1).replace("-", "_"))
        out[d] = names
    return out


class Scope:
    pass


def used_names(m, ix):
    """(identifiers used as names, identifiers used as method or path tail, macro names) of the module's own tokens."""
    skip = []
    for c in m.children.values():
        if c.inline and c.file == m.file and c.decl_item is not None:
            skip.append((c.decl_item.start, c.decl_item.end))
    use_ranges = [(it.start, it.end) for it in m.items if it.kind == "use"]
    toks = [t for t in m.toks if m.lo <= t.s and t.e <= m.hi and t.k in ("id", "p", "st")]
    toks_all = toks
    names = set()
    tails = set()
    macros = set()
    n = len(toks_all)
    # tokens that are inside `use` declarations of nested blocks (fn bodies) are skipped by a scan for `use ... ;`
    in_use_until = -1
    for i, t in enumerate(toks_all):
        if t.s < in_use_until:
            continue
        if any(a <= t.s < b for a, b in skip):
            continue
        if t.k == "st":
            names |= fmt_idents(t.t)
            continue
        if t.k != "id":
            continue
        if t.t == "use" and (i == 0 or toks_all[i - 1].t != "::"):
            # `use Enum::*;` names the enum: a use of it
            if i + 3 < n and toks_all[i + 1].k == "id" and toks_all[i + 2].t == ":" and toks_all[i + 3].t == ":":
                if toks_all[i + 1].t not in ("crate", "self", "super", "std", "core", "alloc"):
                    names.add(toks_all[i + 1].t)
            # skip to the next `;`
            j = i
            while j < n and toks_all[j].t != ";":
                j += 1
            in_use_until = toks_all[j].e if j < n else t.e
            continue
        prev = toks_all[i - 1] if i > 0 else None
        prev2 = toks_all[i - 2] if i > 1 else None
        nxt = toks_all[i + 1] if i + 1 < n else None
        nxt2 = toks_all[i + 2] if i + 2 < n else None
        if prev is not None and prev.t == "." and prev.e == t.s:
            if not (prev2 is not None and prev2.t == "." and prev2.e == prev.s):
                tails.add(t.t)
                continue
        if prev is not None and prev.t == ":" and prev2 is not None and prev2.t == ":" and prev2.e == prev.s and prev.e == t.s:
            tails.add(t.t)
            continue
        if nxt is not None and nxt.t == ":" and nxt.s == t.e and not (nxt2 is not None and nxt2.t == ":" and nxt2.s == nxt.e):
            # `name: Type` (parameter, field, label): not a reference to an item
            continue
        if nxt is not None and nxt.t == "!" and nxt.s == t.e:
            macros.add(t.t)
            continue
        names.add(t.t)
    MB = getattr(ix, "macro_bodies", None)
    if MB is not None:
        for mname in list(macros):
            b = MB.get((m.crate.dir, mname))
            if b:
                names |= b[0]
                tails |= b[1]
    return names, tails, macros


EXT_TRAITS = {"Serialize": {"serialize"}, "Deserialize": {"deserialize"}}


def names_of_text(text):
    from recut import names_in
    return names_in(text)


def trait_methods(ent):
    it = ent.mod.defs[ent.name][2]
    return set(re.findall(r"\bfn\s+([A-Za-z_][A-Za-z0-9_]*)", it.text))


def accessible_mod(ix, x, d, upto_vis=""):
    """can module x name module d by an absolute path (every module on the way visible)"""
    chain = []
    m = d
    while m.parent is not None:
        chain.append(m)
        m = m.parent
    same = x.crate is d.crate
    for c in chain:
        v = c.vis
        if same:
            if v == "" and not x.descends_from(c.parent):
                return False
        else:
            if v != "pub":
                return False
    return True


def sliced(d):
    """a module inside a part_NN slice (the slices are going away: never name them)"""
    return any(re.match(r"part_\d+", p) for p in d.path)


def vis_ok(x, d, vis):
    same = x.crate is d.crate
    if not same:
        return vis == "pub"
    if vis == "":
        return x.descends_from(d)
    if vis.replace(" ", "") == "pub(super)":
        return x.descends_from(d.parent if d.parent else d)
    if vis.replace(" ", "") == "pub(self)":
        return x.descends_from(d)
    return True


def path_of(x, d):
    if x.crate is d.crate:
        return ["crate"] + list(d.path)
    return [d.crate.ident] + list(d.path)


def visible_to(vis, mod, who):
    v = vis.replace(" ", "")
    if v == "":
        return who.descends_from(mod)
    if v == "pub(super)":
        return who.descends_from(mod.parent or mod)
    if v == "pub(self)":
        return who.descends_from(mod)
    if v == "pub":
        return True
    return who.crate is mod.crate  # pub(crate), pub(in path)


def chain_visible(x, ent):
    """could a glob import in module x bring this entity in: every re-export on the way must be visible to the next one"""
    if ent.kind == "ext":
        prev_mod = None
        prev_vis = ""
    elif ent.kind == "mod":
        prev_mod, prev_vis = ent.mod.parent, ent.mod.vis
    else:
        prev_mod, prev_vis = ent.mod, ent.vis
    for hop, uv in ent.chain:
        if prev_mod is not None and not visible_to(prev_vis, prev_mod, hop):
            return False
        prev_mod, prev_vis = hop, uv
    if prev_mod is None:
        return True
    return visible_to(prev_vis, prev_mod, x)


class Tool:
    def __init__(self, repo, crates=None):
        self.ix = Index(repo)
        self.ix.macro_bodies = {}
        for m in self.ix.mods:
            for it in m.items:
                if it.kind == "macro_rules" and it.name:
                    a, b, c = names_of_text(it.text)
                    old = self.ix.macro_bodies.get((m.crate.dir, it.name), (set(), set()))
                    self.ix.macro_bodies[(m.crate.dir, it.name)] = (old[0] | a, old[1] | b)
        self.deps = crate_deps(self.ix)
        self.need = collections.defaultdict(set)
        self.ws_deps = set()
        sec = None
        for line in read(self.ix.repo + "/Cargo.toml").splitlines():
            st = line.strip()
            if st.startswith("["):
                sec = st
            elif sec == "[workspace.dependencies]":
                mm = re.match(r"([A-Za-z0-9_\-]+)\s*=", st)
                if mm:
                    self.ws_deps.add(mm.group(1).replace("-", "_"))
        self.only = set(crates) if crates else None
        self.stats = collections.Counter()
        self.kept = collections.defaultdict(list)

    def dep_ok(self, x, d):
        if x.crate is d.crate or x.crate.dir == d.crate.dir:
            return True
        return d.crate.ident in self.deps.get(x.crate.dir, set())

    def candidates(self, x, ent, glob_segs, name):
        """import paths for an entity in preference order: the defining module, then the public re-exports that stay (a private
        `use` of an intermediate module is rewritten by this very run, so it is never named), then the slice paths"""
        out = []
        late = []
        scope = None
        if ent.kind == "def" and ent.dkind != "macro":
            v = ent.vis.replace(" ", "")
            if v in ("", "pub(self)"):
                scope = ent.mod
            elif v == "pub(super)":
                scope = ent.mod.parent or ent.mod
            if scope is not None and not x.descends_from(scope):
                return []  # the glob could not bring this name into x: not a use of it
        if ent.kind == "variant":
            d = ent.mod
            if accessible_mod(self.ix, x, d) and vis_ok(x, d, ent.vis) and self.dep_ok(x, d):
                out.append(path_of(x, d) + [ent.name, ent.ext[0]])
            return out
        if ent.kind == "def":
            d = ent.mod
            if ent.dkind == "macro":
                if ent.vis == "pub" and self.dep_ok(x, d):
                    out.append(["crate" if x.crate is d.crate else d.crate.ident, name])
            else:
                ok = accessible_mod(self.ix, x, d) and vis_ok(x, d, ent.vis) and self.dep_ok(x, d)
                if ok:
                    out.append(path_of(x, d) + [ent.name])
        elif ent.kind == "mod":
            d = ent.mod
            if d.path and accessible_mod(self.ix, x, d) and self.dep_ok(x, d):
                out.append(path_of(x, d))
        elif ent.kind == "ext":
            root = ent.ext[0]
            if root in ("std", "core", "alloc") or root in self.deps.get(x.crate.dir, set()):
                out.append(list(ent.ext))
            elif root in self.ws_deps:
                self.need[x.crate.dir].add(root)
                out.append(list(ent.ext))
        if ent.kind in ("def", "mod", "ext"):
            for hop, uvis in ent.chain:
                if uvis == "":
                    continue
                if scope is not None and not hop.descends_from(scope):
                    continue
                base_ok = (not hop.path and hop.parent is None) or accessible_mod(self.ix, x, hop)
                same = x.crate is hop.crate
                if not (base_ok and self.dep_ok(x, hop)) or sliced(hop):
                    continue
                if not same and uvis != "pub":
                    continue
                out.append(path_of(x, hop) + [ent.name if ent.kind == "def" and ent.name != name else name])
        out += late
        if not out and ent.kind == "def" and scope is not None:
            out.append(path_of(x, ent.mod) + [ent.name])
        if not out and ent.kind in ("def", "mod"):
            out.append(path_of(x, ent.mod) + ([ent.name] if ent.kind == "def" else []))
        return out

    def anon_ok(self, x, ent, path):
        if ent.kind == "def" and ent.dkind != "macro":
            d = ent.mod
            return accessible_mod(self.ix, x, d) and vis_ok(x, d, ent.vis) and self.dep_ok(x, d)
        if ent.kind == "ext":
            return True
        return False

    def run(self):
        ix = self.ix
        plan = {}
        # demand propagation: retained `super` globs
        demand = {}
        info = {}
        for m in ix.mods:
            if m.parent is None and not m.path and m.file.endswith(("lib.rs", "main.rs")) and False:
                continue
            info[id(m)] = used_names(m, ix)
        retained_children = collections.defaultdict(list)
        for m in ix.mods:
            for u in m.uses:
                if u.glob and self.is_retained_super(m, u):
                    t = self.target(m, u)
                    if t is not None:
                        retained_children[id(t)].append(m)
        def demand_of(m, seen=()):
            names, tails, macros = info[id(m)]
            names, tails, macros = set(names), set(tails), set(macros)
            for c in retained_children.get(id(m), []):
                if id(c) in seen:
                    continue
                n2, t2, m2 = demand_of(c, seen + (id(m),))
                local = set(c.defs) | {u.name for u in c.uses if not u.glob} | set(c.children)
                names |= (n2 - local)
                tails |= t2
                macros |= m2
            return names, tails, macros
        for m in ix.mods:
            if self.only is not None and m.crate.dir.split("/")[-1] not in self.only:
                continue
            if m.crate.dir == ix.repo:
                continue  # the root package (golden tests of Tier 1): untouched
            if m.crate.kind == "test" or "/tests/" in m.file:
                continue  # integration tests keep `use the_crate::*` (DEBT of DOS-94)
            if m.crate.dir.split("/")[-1] in SKIP_IMPORTERS or (SKIP_DEPENDENTS and ("s3lite_service_core" in self.deps.get(m.crate.dir, set()) or "s3lite_services" in self.deps.get(m.crate.dir, set()))):
                continue
            globs = [u for u in m.uses if u.glob]
            if not globs:
                continue
            edits = self.module_edits(m, globs, demand_of(m))
            if edits:
                plan.setdefault(m.file, []).extend(edits)
        return plan

    def target(self, m, u):
        ent = self.ix.resolve(m, u.segs) if u.segs else None
        if ent is not None and ent.kind == "mod":
            return ent.mod
        return None

    def is_retained_super(self, m, u):
        if not m.is_test():
            return False
        return all(s == "super" for s in u.segs) and u.vis == ""

    def module_edits(self, m, globs, dem):
        ix = self.ix
        names, tails, macros = dem
        local = set(m.defs) | set(m.children)
        for u in m.uses:
            if not u.glob and u.name:
                local.add(u.name)
        edits = []
        taken = set()
        anon_seen = set()
        cfg_names = set()
        by_item = collections.OrderedDict()
        for u in globs:
            by_item.setdefault(id(u.item), (u.item, []))[1].append(u)
        for it, us in by_item.values():
            verdicts = []
            for u in us:
                if u.vis != "":
                    verdicts.append("reexport")
                elif self.is_retained_super(m, u):
                    verdicts.append("test-super")
                elif self.target(m, u) is None:
                    verdicts.append("external-or-enum")
                elif self.target(m, u).crate.ident in KEEP_TARGETS:
                    verdicts.append("kept-facade")
                else:
                    verdicts.append(None)
            if any(v is not None for v in verdicts):
                multi = len(us) > 1 or len(parse_use(it)) > 1
                if multi and any(v is None for v in verdicts):
                    self.kept["mixed-item"].append((m, us[0]))
                    continue
                for u, v in zip(us, verdicts):
                    if v is not None:
                        self.kept[v].append((m, u))
                if all(v is not None for v in verdicts):
                    continue
            lst = []
            for u, v in zip(us, verdicts):
                if v is not None:
                    continue
                t = self.target(m, u)
                take = []
                for name, ent in sorted(ix.exports(t).items()):
                    if name in local or name in taken or ent.kind == "sub":
                        continue
                    if not chain_visible(m, ent):
                        continue
                    want = name in names
                    if ent.kind == "ext" and name in macros:
                        want = True
                    if not want and ent.kind == "ext" and EXT_TRAITS.get(name) and EXT_TRAITS[name] & tails:
                        want = True
                    if not want and ent.kind == "def" and ent.dkind == "trait":
                        try:
                            want = bool(trait_methods(ent) & tails)
                        except Exception:
                            want = False
                    if ent.kind == "def" and ent.dkind == "macro":
                        want = name in macros and ent.vis == "pub"
                    if not want:
                        continue
                    cands = self.candidates(m, ent, u.segs, name)
                    if not cands:
                        continue
                    take.append((name, cands[0], ent))
                    ent_cfg = False
                    if ent.kind == "def" and ent.dkind != "macro":
                        ent_cfg = ent.mod.defs[ent.name][2].cfg_test or (ent.mod.is_test() and not m.is_test())
                    elif ent.kind in ("mod", "variant"):
                        ent_cfg = ent.mod.is_test() and not m.is_test()
                    if ent_cfg:
                        cfg_names.add(name)
                    taken.add(name)
                for au, aent in ix.anon_imports(t):
                    cands = self.candidates(m, aent, u.segs, aent.name or (aent.ext[-1] if aent.ext else "_"))
                    if not cands or not self.anon_ok(m, aent, cands[0]):
                        continue
                    path = cands[0]
                    if path[-1] == "_":
                        continue
                    key = tuple(path)
                    if key in anon_seen:
                        continue
                    anon_seen.add(key)
                    take.append(("_", path, aent))
                lst.append((u, take, set(cfg_names)))
            edits.append((it, lst))
        return edits

    # ---- text
    def render(self, m, it, lst):
        attrs = [a for a in it.attrs if not a.startswith("#![")]
        pref = "".join(a + "\n" for a in attrs)
        groups = collections.OrderedDict()
        anon_lines = []
        CFG = "#[cfg(test)]" + chr(10)
        for u, take, cfgn in lst:
            for name, path, ent in take:
                flag = name in cfgn
                if name == "_":
                    anon_lines.append((CFG if flag else "") + "use %s as _;" % "::".join(path))
                    continue
                if path[-1] != name:
                    anon_lines.append((CFG if flag else "") + "use %s as %s;" % ("::".join(path), name))
                    continue
                if len(path) < 2:
                    groups.setdefault((flag, ()), []).append((name, path))
                    continue
                groups.setdefault((flag, tuple(path[:-1])), []).append((name, path))
        # explicit entries of a mixed `use a::{X, y::*}` item are kept
        extra = []
        all_entries = []
        try:
            from rsx import parse_use
            all_entries = parse_use(it)
        except Exception:
            all_entries = []
        for segs, alias, glob_ in all_entries:
            if not glob_:
                extra.append("use %s%s;" % ("::".join(segs), " as " + alias if alias else ""))
        lines = []
        for (flag, prefix), names in sorted(groups.items()):
            pre = CFG if flag else ""
            ns = sorted(set(n for n, p in names))
            if not prefix:
                for n in ns:
                    lines.append(pre + "use %s;" % n)
                continue
            base = "::".join(prefix)
            if len(ns) == 1:
                lines.append(pre + "use %s::%s;" % (base, ns[0]))
            else:
                one = "use %s::{%s};" % (base, ", ".join(ns))
                if len(one) <= LINE:
                    lines.append(pre + one)
                else:
                    body = []
                    cur = ""
                    for n in ns:
                        piece = n + ","
                        if len(cur) + len(piece) + 5 > 100:
                            body.append("    " + cur.strip())
                            cur = ""
                        cur += piece + " "
                    body.append("    " + cur.strip())
                    lines.append(pre + "use %s::{" % base + chr(10) + chr(10).join(body) + chr(10) + "};")
        lines += sorted(set(anon_lines))
        lines += extra
        return "".join(pref + l + "\n" for l in lines).rstrip("\n")

    def apply(self, plan):
        n = 0
        for file, edits in plan.items():
            text = read(file)
            mods = self.ix.by_file[file]
            m0 = mods[0]
            # edits carry the module (for access checks): re-render with the module of the item
            items = []
            for it, lst in edits:
                items.append((it.astart, it.end, it, lst))
            items.sort(key=lambda x: -x[0])
            for s, e, it, lst in items:
                owner = next(mm for mm in mods if it in mm.items)
                new = self.render(owner, it, lst)
                if new == "" and text[e : e + 1] == chr(10):
                    e += 1
                text = text[:s] + new + text[e:]
                n += 1
            with open(file, "w", encoding="utf-8", newline="") as f:
                f.write(text)
        for cdir, roots in self.need.items():
            p = cdir + "/Cargo.toml"
            t = read(p)
            for root in sorted(roots):
                if re.search(r"^%s\s*=" % re.escape(root), t, re.M):
                    continue
                line = "%s = { workspace = true }" % root.replace("_", "-") if False else "%s = { workspace = true }" % root
                t = re.sub(r"(?m)^\[dependencies\]\s*$", "[dependencies]" + chr(10) + line, t, count=1)
            with open(p, "w", encoding="utf-8", newline="") as fh:
                fh.write(t)
            print("dependencies added to", p, sorted(roots))
        return n


def main():
    args = sys.argv[1:]
    crates = None
    if "--crates" in args:
        crates = args[args.index("--crates") + 1].split(",")
    t = Tool(REPO, crates)
    plan = t.run()
    cnt = sum(len(v) for v in plan.values())
    kept = {k: len(v) for k, v in t.kept.items()}
    print("files", len(plan), "glob items to rewrite", cnt, "kept", kept)
    if "--report" in args:
        per = collections.Counter()
        for k, lst in t.kept.items():
            for m, u in lst:
                per[(m.crate.dir.split("/")[-1], k)] += 1
        for k, v in sorted(per.items()):
            print(k, v)
    if "--apply" in args:
        print("applied", t.apply(plan))


if __name__ == "__main__":
    main()
