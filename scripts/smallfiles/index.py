"""Module index of the workspace for the smallfiles tools: module tree, defined names, `use` declarations and the export set
of every module (what a glob import of the module brings in).  Lexical only (see rsx.py); visibility is approximated and the
compiler is the judge afterwards.
"""
import glob
import os
import re

from rsx import scan, parse_items, parse_use, match_close


def read(path):
    with open(path, encoding="utf-8", newline="") as f:
        return f.read()


class Use:
    __slots__ = ("segs", "alias", "glob", "vis", "cfg_test", "item", "mod", "attrs")

    def __init__(self, segs, alias, glob_, vis, cfg_test, item, mod, attrs):
        self.segs = segs
        self.alias = alias
        self.glob = glob_
        self.vis = vis
        self.cfg_test = cfg_test
        self.item = item
        self.mod = mod
        self.attrs = attrs

    @property
    def name(self):
        if self.alias:
            return self.alias
        return self.segs[-1] if self.segs else None


class Mod:
    def __init__(self, crate, path, file, parent, name):
        self.crate = crate
        self.path = path
        self.file = file
        self.parent = parent
        self.name = name
        self.children = {}
        self.vis = ""
        self.cfg_test = False
        self.text = None
        self.toks = None
        self.lo = 0
        self.hi = 0
        self.inline = False
        self.items = []
        self.defs = {}
        self.uses = []
        self.dirbase = None
        self.decl_item = None  # the `mod x` item in the parent that declares this module
        self.in_test_dir = False

    @property
    def root(self):
        m = self
        while m.parent is not None:
            m = m.parent
        return m

    def is_test(self):
        m = self
        while m is not None:
            if m.cfg_test or m.in_test_dir:
                return True
            m = m.parent
        return False

    def descends_from(self, other):
        m = self
        while m is not None:
            if m is other:
                return True
            m = m.parent
        return False

    def __repr__(self):
        return "<Mod %s::%s>" % (self.crate.ident, "::".join(self.path))


def enum_variants(item):
    """names of the variants of an enum item"""
    from rsx import scan as _scan, match_close as _mc
    toks = [t for t in _scan(item.text, keep_comments=False)]
    start = next((i for i, t in enumerate(toks) if t.t == "{"), None)
    if start is None:
        return []
    out = []
    depth = 0
    for i in range(start, len(toks)):
        t = toks[i]
        if t.k == "p" and t.t in "([{":
            depth += 1
        elif t.k == "p" and t.t in ")]}":
            depth -= 1
            if depth == 0:
                break
        elif depth == 1 and t.k == "id" and toks[i - 1].t in ("{", ",", "]"):
            out.append(t.t)
    return out


def visible_to(vis, mod, who):
    """can module `who` name an item of `mod` that has visibility `vis`"""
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


def effective_vis(ent, tgt):
    """visibility of the name `ent` as module `tgt` has it in its table"""
    if ent.chain and ent.chain[-1][0] is tgt:
        return ent.chain[-1][1]
    if ent.kind == "mod" and ent.mod.parent is tgt:
        return ent.mod.vis
    if ent.kind in ("def", "variant") and ent.mod is tgt:
        return ent.vis
    return "pub"


class Ent:
    """What a name stands for: kind mod | def | ext | sub; chain = re-export hops [(Mod, vis)] from the definition outward."""
    __slots__ = ("kind", "mod", "name", "dkind", "vis", "ext", "chain")

    def __init__(self, kind, mod=None, name=None, dkind=None, vis="", ext=None, chain=()):
        self.kind = kind
        self.mod = mod
        self.name = name
        self.dkind = dkind
        self.vis = vis
        self.ext = ext
        self.chain = chain

    def via(self, mod, vis):
        return Ent(self.kind, self.mod, self.name, self.dkind, self.vis, self.ext, self.chain + ((mod, vis),))


class Crate:
    def __init__(self, ident, dirpath, kind, root_file):
        self.ident = ident
        self.dir = dirpath
        self.kind = kind  # lib | bin | test
        self.root_file = root_file
        self.root = None


class Index:
    def __init__(self, repo):
        self.repo = repo.replace(chr(92), "/")
        self.libs = {}  # ident -> Crate
        self.crates = []
        self.mods = []
        self.by_file = {}  # file -> [Mod] (file module first)
        self._ex = {}
        self._cur = {}
        self._prev = {}
        self._cut = False
        self._busy = set()
        self.missing = []
        self.load_all()
        self.define_macro_items()
        self.settle()

    # ---- loading
    def lib_ident(self, cdir):
        toml = read(os.path.join(cdir, "Cargo.toml"))
        m = re.search(r"^\[lib\][^\[]*?^name\s*=\s*\"([^\"]+)\"", toml, re.M | re.S)
        if m:
            return m.group(1)
        m = re.search(r"^\[package\][^\[]*?^name\s*=\s*\"([^\"]+)\"", toml, re.M | re.S)
        return m.group(1).replace("-", "_")

    def load_all(self):
        dirs = [self.repo] + [p.replace(chr(92), "/") for p in sorted(glob.glob(self.repo + "/crates/*"))]
        roots = []
        for d in dirs:
            if not os.path.isfile(d + "/Cargo.toml"):
                continue
            ident = self.lib_ident(d)
            lib = d + "/src/lib.rs"
            if os.path.isfile(lib):
                c = Crate(ident, d, "lib", lib)
                self.libs[ident] = c
                roots.append(c)
            main = d + "/src/main.rs"
            if os.path.isfile(main):
                roots.append(Crate(ident + "_bin", d, "bin", main))
            for b in [p.replace(chr(92), "/") for p in sorted(glob.glob(d + "/src/bin/*.rs"))]:
                roots.append(Crate(ident + "_bin_" + os.path.basename(b)[:-3], d, "bin", b))
            for t in [p.replace(chr(92), "/") for p in sorted(glob.glob(d + "/tests/*.rs"))]:
                roots.append(Crate(ident + "_test_" + os.path.basename(t)[:-3], d, "test", t))
            for t in [p.replace(chr(92), "/") for p in sorted(glob.glob(d + "/tests/*/main.rs"))]:
                roots.append(Crate(ident + "_test_" + os.path.basename(os.path.dirname(t)), d, "test", t))
        for c in roots:
            self.crates.append(c)
            c.root = self.load_file_mod(c, (), c.root_file, None, "", False, None, "")
            c.root.in_test_dir = c.kind == "test"

    def load_file_mod(self, crate, path, file, parent, vis, cfg_test, decl_item, name):
        text = read(file)
        m = Mod(crate, path, file, parent, name)
        m.vis = vis
        m.cfg_test = cfg_test
        m.decl_item = decl_item
        m.text = text
        m.toks = scan(text)
        m.lo = 0
        m.hi = len(text)
        base = os.path.basename(file)
        if base in ("mod.rs", "lib.rs", "main.rs") or parent is None:
            m.dirbase = os.path.dirname(file)
        else:
            m.dirbase = file[:-3]
        if parent is not None:
            parent.children[name] = m
            m.in_test_dir = parent.in_test_dir
        self.mods.append(m)
        self.by_file.setdefault(file, []).append(m)
        self.fill(m)
        return m

    def fill(self, m):
        items = parse_items(m.text, m.lo, m.hi, m.toks)
        m.items = items
        for it in items:
            if it.kind == "mod" and it.name:
                self.declare_mod(m, it)
            elif it.kind == "use":
                try:
                    for segs, alias, glob_ in parse_use(it):
                        m.uses.append(Use(segs, alias, glob_, it.vis, it.cfg_test, it, m, it.attrs))
                except Exception:
                    pass
            elif it.kind in ("fn", "struct", "enum", "union", "trait", "type", "const", "static") and it.name:
                m.defs[it.name] = (it.kind, it.vis, it)
            elif it.kind == "macro_rules" and it.name:
                m.defs[it.name] = ("macro", "pub" if it.macro_export else "", it)

    def declare_mod(self, m, it):
        toks = [t for t in it.toks if t.k != "cm"]
        has_body = toks and toks[-1].t == "}"
        if has_body:
            # inline module: find its braces
            lbrace = next(i for i, t in enumerate(toks) if t.t == "{")
            lo = toks[lbrace].e
            hi = toks[-1].s
            c = Mod(m.crate, m.path + (it.name,), m.file, m, it.name)
            c.vis = it.vis
            c.cfg_test = it.cfg_test
            c.decl_item = it
            c.text = m.text
            c.toks = m.toks
            c.lo = lo
            c.hi = hi
            c.inline = True
            c.dirbase = os.path.join(m.dirbase, it.name)
            c.in_test_dir = m.in_test_dir
            m.children[it.name] = c
            self.mods.append(c)
            self.by_file.setdefault(m.file, []).append(c)
            self.fill(c)
            return
        pathattr = None
        for a in it.attrs:
            mm = re.match(r'#\[\s*path\s*=\s*"([^"]+)"\s*\]', a)
            if mm:
                pathattr = mm.group(1)
        cands = []
        if pathattr:
            cands.append(os.path.normpath(os.path.join(m.dirbase if m.inline else os.path.dirname(m.file), pathattr)).replace(chr(92), "/"))
        else:
            fname = it.name[2:] if it.name.startswith("r#") else it.name
            cands.append(m.dirbase + "/" + fname + ".rs")
            cands.append(m.dirbase + "/" + fname + "/mod.rs")
        for f in cands:
            if os.path.isfile(f):
                self.load_file_mod(m.crate, m.path + (it.name,), f, m, it.vis, it.cfg_test, it, it.name)
                return
        self.missing.append((m.file, it.name))

    def define_macro_items(self):
        """items defined by macro invocations (`str_newtype!(Name)`): the macros whose body declares `struct $x` make the
        first identifier of their invocation a type of the module that invokes them"""
        defining = {}
        for m in self.mods:
            for it in m.items:
                if it.kind == "macro_rules" and it.name:
                    mm = re.search(r"\b(?:struct|enum|union|type|trait)\s+\$\s*([A-Za-z_]\w*)", it.text)
                    if mm:
                        vis = "pub" if re.search(r"\bpub\s+(?:struct|enum|union|type|trait)\s+\$", it.text) else ""
                        defining[(m.crate.dir, it.name)] = vis
        changed = True
        while changed:
            changed = False
            for m in self.mods:
                for it in m.items:
                    if it.kind == "macro_rules" and it.name and (m.crate.dir, it.name) not in defining:
                        for mm in re.finditer(r"([A-Za-z_]\w*)!\s*[({\[]\s*\$\s*[A-Za-z_]", it.text):
                            if (m.crate.dir, mm.group(1)) in defining:
                                defining[(m.crate.dir, it.name)] = defining[(m.crate.dir, mm.group(1))]
                                changed = True
                                break
        for m in self.mods:
            for it in m.items:
                if it.kind != "macro_call" or (m.crate.dir, it.macro_name) not in defining:
                    continue
                toks = [t for t in it.toks if t.k != "cm"]
                i = 0
                while i < len(toks) and toks[i].t != "(" and toks[i].t != "{" and toks[i].t != "[":
                    i += 1
                i += 1
                while i < len(toks) and toks[i].t == "#":
                    j = i + 1
                    if j < len(toks) and toks[j].t == "[":
                        i = match_close(toks, j) + 1
                    else:
                        break
                if i < len(toks) and toks[i].k == "id":
                    m.defs[toks[i].t] = ("struct", defining[(m.crate.dir, it.macro_name)], it)

    # ---- resolution
    def lookup(self, mod, name):
        return self.exports(mod).get(name)

    def exports(self, mod):
        """What a glob import of `mod` brings in.  Re-export cycles are resolved by passes: a module that is being computed
        answers with its table of the previous pass; `settle` repeats until the tables stop growing."""
        key = id(mod)
        if key in self._cur:
            return self._cur[key]
        if key in self._busy:
            return self._prev.get(key, {})
        self._busy.add(key)
        ex = {}
        for n, c in mod.children.items():
            ex[n] = Ent("mod", mod=c)
        for n, (kind, vis, it) in mod.defs.items():
            ex[n] = Ent("def", mod=mod, name=n, dkind=kind, vis=vis)
        for u in mod.uses:
            if u.glob or not u.segs:
                continue
            ent = self.resolve(mod, u.segs)
            if ent is not None and u.name and u.name != "_" and not any(h is mod for h, _ in ent.chain):
                ex[u.name] = ent.via(mod, u.vis) if ent.kind != "sub" else ent
        for u in mod.uses:
            if not u.glob or not u.segs:
                continue
            ent = self.resolve(mod, u.segs)
            if ent is not None and ent.kind == "mod":
                for n, v in self.exports(ent.mod).items():
                    if n not in ex and not any(h is mod for h, _ in v.chain) and visible_to(effective_vis(v, ent.mod), ent.mod, mod):
                        ex[n] = v.via(mod, u.vis) if v.kind != "sub" else v
            elif ent is not None and ent.kind == "def" and ent.dkind == "enum":
                for v in enum_variants(ent.mod.defs[ent.name][2]):
                    if v not in ex:
                        ex[v] = Ent("variant", mod=ent.mod, name=ent.name, vis=ent.vis, ext=(v,))
        self._busy.discard(key)
        self._cur[key] = ex
        return ex

    def settle(self):
        last = -1
        for _ in range(6):
            self._cur = {}
            self._busy = set()
            total = 0
            for m in self.mods:
                total += len(self.exports(m))
            self._prev = self._cur
            if total == last:
                break
            last = total
        self._ex = self._cur

    def anon_imports(self, mod, seen=None):
        """[(Use, Ent)] of the `use path as _;` imports a glob of `mod` brings in (traits in scope)"""
        if seen is None:
            seen = set()
        if id(mod) in seen:
            return []
        seen.add(id(mod))
        out = []
        for u in mod.uses:
            if u.segs and not u.glob and u.alias == "_":
                ent = self.resolve(mod, u.segs)
                if ent is not None and ent.kind != "sub":
                    out.append((u, ent.via(mod, u.vis)))
        for u in mod.uses:
            if u.glob and u.segs:
                ent = self.resolve(mod, u.segs)
                if ent is not None and ent.kind == "mod":
                    for a, e in self.anon_imports(ent.mod, seen):
                        out.append((a, e.via(mod, u.vis)))
        return out

    def resolve(self, mod, segs):
        return self._resolve(mod, segs)

    def _resolve(self, mod, segs):
        if not segs:
            return None
        first = segs[0]
        i = 1
        if first == "crate":
            cur = Ent("mod", mod=mod.root)
        elif first == "self":
            cur = Ent("mod", mod=mod)
        elif first == "super":
            m = mod
            i = 0
            while i < len(segs) and segs[i] == "super":
                m = m.parent if m.parent is not None else m
                i += 1
            cur = Ent("mod", mod=m)
        else:
            cur = None
            ch = mod.children.get(first)
            if ch is not None:
                cur = Ent("mod", mod=ch)
            else:
                d = mod.defs.get(first)
                if d is not None:
                    cur = Ent("def", mod=mod, name=first, dkind=d[0], vis=d[1])
                else:
                    cur = self.lookup(mod, first)
                if cur is not None and cur.kind not in ("mod",) and not (cur.kind == "def" and cur.dkind in ("enum",)):
                    cur = None
            if cur is None:
                lib = self.libs.get(first)
                if lib is not None and lib.root is not None:
                    cur = Ent("mod", mod=lib.root)
                else:
                    return Ent("ext", ext=tuple(segs))
        while i < len(segs):
            if cur.kind != "mod":
                return Ent("sub", ext=tuple(segs[i:]))
            nxt = self.lookup(cur.mod, segs[i])
            if nxt is None:
                return None
            cur = nxt
            i += 1
        return cur

    # ---- helpers for tools
    def mod_path_str(self, mod):
        return "::".join((mod.crate.ident,) + mod.path)

    def file_mods(self):
        return list(self.by_file.items())
