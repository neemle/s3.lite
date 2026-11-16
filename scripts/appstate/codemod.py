#!/usr/bin/env python3
"""Step A codemod of the AppState migration: move process-wide statics into per-context state structs and rewrite
every use site `globalFoo` -> `app().<ctx>.<field>` (plan: scripts/appstate/map.json).

    python scripts/appstate/codemod.py --ctx iam,cfg            # generate the context files + rewrite everything
    python scripts/appstate/codemod.py --ctx iam --rewrite-only  # re-run after a rebase (new uses of old names)
    python scripts/appstate/codemod.py --ctx iam --dry-run       # report only
    python scripts/appstate/codemod.py --ambiguous               # list uses of the generic (non `global*`) names

What it does, per selected context:
1. generate `crates/s3lite-services/src/cmd/app_state/<ctx>.rs` from the static items (type, initializer and the comment
   above each one are copied verbatim; the file gets the union of the defining files' `use` lines);
2. delete the static items from their files;
3. rewrite the identifier at every use site in crates/, src/, tests/ (comments and strings are left alone); inside a
   `use` item the name is removed from the import list;
4. rebuild `app_state/mod.rs` (the AppState struct lists every generated context).
It is idempotent: a name that has no definition left is only rewritten.  The compiler finishes what a token scan cannot
(private types a context file cannot name, a local variable called `app`).
"""
import argparse
import json
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import rsscan as R  # noqa: E402

ROOT = os.path.dirname(os.path.dirname(HERE))
MAP = os.path.join(HERE, "map.json")
APP_DIR = "crates/s3lite-services/src/cmd/app_state"
SCOPE_CRATES = ("s3lite-services", "s3lite-api", "root")  # the crates that can name a services static
IDENT = re.compile(r"[A-Za-z_]\w*")
HEADER = "#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]"
PATH_SEG = re.compile(r"((?:[a-z_]\w*|crate|self|super)::)+$")
# generic names (no `global` prefix) are only rewritten where they cannot be a local binding or a field
GENERIC_BAD_PREV = re.compile(r"(?:\.|\blet\s+|\bmut\s+|\bfn\s+|\bstruct\s+|\benum\s+|\btype\s+|\bconst\s+|\bstatic\s+|\bref\s+|'|\bas\s+)$")


def load_map():
    with open(MAP, encoding="utf-8") as f:
        return json.load(f)


def is_generic(name):
    return not name.startswith(("global", "Global"))


def eol_of(text):
    return "\r\n" if "\r\n" in text else "\n"


def block_start(text, start):
    """Offset of the first line of the comment/attribute block directly above the item that starts at `start`."""
    pos = start
    while pos > 0:
        prev = text.rfind(chr(10), 0, pos - 1) + 1
        line = text[prev:pos].strip()
        if (line.startswith("//") and not line.startswith("//!")) or line.startswith("#["):
            pos = prev
        else:
            break
    return pos


def definition_block(text, code, s):
    """(start, end) of the static item `s` with the comment/attribute lines above it and the rest of its last line."""
    start = block_start(text, s["start"])
    end = s["end"]
    nl = code.find(chr(10), end)
    nl = len(code) if nl < 0 else nl
    if code[end:nl].strip() == "":
        end = min(nl + 1, len(text))
    return start, end


def leading_docs(text, s):
    """The `//` comment lines directly above the item, as `///` doc lines."""
    block = text[block_start(text, s["start"]):s["start"]]
    lines = [l.strip() for l in block.splitlines() if l.strip().startswith("//")]
    return [("/// " + l.lstrip("/").strip()).rstrip() for l in lines]


def use_lines(text, code):
    """Top-level `use` items of a file (as written), minus relative (`super::`/`self::`) ones."""
    out = []
    for m in re.finditer(r"(?m)^use\s[^;]*;", code):
        item = text[m.start():m.end()].strip()
        if re.match(r"use\s+(super|self)::", item):
            continue
        out.append(re.sub(r"\s+", " ", item))
    return out


def gather(mp, ctx, root):
    """{field: dict(name, docs, ty, init)} per defining file for context `ctx`, plus the union of imports."""
    items, imports, defs = [], [], {}
    for name, info in mp["statics"].items():
        if info["ctx"] != ctx:
            continue
        path = os.path.join(root, info["file"])
        text = R.read(path)
        code = R.blank(text)
        found = [s for s in R.module_statics(text, code) if s["name"] == name]
        if not found:
            continue
        s = found[0]
        items.append((info["file"], name, info["field"], leading_docs(text, s), s["ty"], s["init"]))
        for u in use_lines(text, code):
            if u not in imports:
                imports.append(u)
        defs.setdefault(info["file"], []).append(name)
    return items, imports, defs


def bindings(item):
    """Names a `use` item binds (the alias, else the last path segment); globs bind nothing."""
    body = re.sub(r"^use\s+", "", item.rstrip(";").strip())
    names = []
    for part in re.split(r"[{},]", body):
        part = part.strip()
        if not part or part.endswith("*"):
            continue
        m = re.search(r"\bas\s+(\w+)$", part)
        names.append(m.group(1) if m else part.split("::")[-1].strip())
    return [n for n in names if n and n != "self"]


def dedupe_imports(imports):
    """The imports of the defining files minus the ones the context file has already (same item or same bound name)."""
    seen, out = {"prelude"}, []
    flat = []
    for u in imports:
        m = re.match(r"use\s+([\w:]+)::\{([^{}]*)\};$", u)
        flat += ["use %s::%s;" % (m.group(1), p.strip()) for p in m.group(2).split(",") if p.strip()] if m else [u]
    for u in flat:
        if u in ("use crate::prelude::*;", "use super::super::*;"):
            continue
        names = bindings(u)
        if names and all(n in seen for n in names):
            continue
        seen.update(names)
        out.append(u)
    return out


def prune_imports(text):
    """Drop the top-level `use` lines of a generated context file whose bound names are not used in the rest of it."""
    lines = text.split("\n")
    body = "\n".join(l for l in lines if not l.startswith("use "))
    out = []
    for l in lines:
        if l.startswith("use ") and l.rstrip().endswith(";") and "*" not in l:
            names = bindings(l)
            if names and not any(re.search(r"\b%s\b" % re.escape(n), body) for n in names):
                continue
        out.append(l)
    return "\n".join(out)


def render_ctx(mp, ctx, items, imports):
    c = mp["contexts"][ctx]
    out = ["//! AppState context `%s`: %s." % (ctx, c["doc"]), HEADER, "use super::super::*;", "use crate::prelude::*;"]
    out += dedupe_imports(imports)
    out += ["", "s3lite_state::state_struct! {", "    /// %s." % c["doc"], "    pub struct %s {" % c["struct"]]
    for _file, name, field, docs, ty, init in sorted(items, key=lambda i: (i[0], i[2])):
        out += ["        " + d for d in docs] or []
        out += ["        /// Was `static %s`." % name]
        out += ["        pub %s: %s = %s;" % (field, ty, init)]
    out += ["    }", "}", ""]
    return prune_imports("\n".join(out))


def write_mod(mp, root):
    present = [c for c in mp["contexts"] if os.path.exists(os.path.join(root, APP_DIR, c + ".rs"))]
    out = ["//! The process state of the server: one `AppState`, built once in a `static`, reached through [`app()`].", "//!",
           "//! Step A of the AppState migration (spec \"AppState design\"): the `global*` statics of the Go port are fields of the",
           "//! per-context structs below, with exactly the type and initial value they had, so every use site only changed from",
           "//! `globalFoo` to `app().<ctx>.foo`. Steps B and C turn the accessor into explicit parameters and delete it.", HEADER, ""]
    out += ["mod %s;" % c for c in present]
    out += [""] + ["pub use %s::*;" % c for c in present] + [""]
    out += ["pub struct AppState {"] + ["    pub %s: %s," % (c, mp["contexts"][c]["struct"]) for c in present] + ["}", ""]
    out += ["impl AppState {", "    /// A fresh state with every field at its initial value (the process uses one `static`, tests build their own).",
            "    pub const fn new() -> Self {", "        AppState {"]
    out += ["            %s: %s::new()," % (c, mp["contexts"][c]["struct"]) for c in present]
    out += ["        }", "    }", "}", "", "impl Default for AppState {", "    fn default() -> Self {", "        Self::new()", "    }", "}", "",
            "impl AppState {", "    /// Builder of a partial state for tests: every context starts at its initial value, a test installs the fakes it needs.",
            "    pub fn builder() -> AppStateBuilder {", "        AppStateBuilder { state: AppState::new() }", "    }", "}", "",
            "/// See [`AppState::builder`]. Services that a test does not install stay unset and answer `NotInitialized`.",
            "pub struct AppStateBuilder {", "    state: AppState,", "}", "",
            "impl AppStateBuilder {", "    /// Run `f` on the state under construction (install a fake, set a flag).",
            "    pub fn with(self, f: impl FnOnce(&AppState)) -> Self {", "        f(&self.state);", "        self", "    }", "",
            "    pub fn build(self) -> AppState {", "        self.state", "    }", "}", "",
            "static APP: AppState = AppState::new();", "",
            "/// The process-wide state: a constant address, no lock, no reference count (hot paths call it freely).",
            "#[inline(always)]", "pub fn app() -> &'static AppState {", "    &APP", "}", ""]
    R.write(os.path.join(root, APP_DIR, "mod.rs"), "\n".join(out))


def use_item_spans(code):
    return [(m.start(), m.end()) for m in re.finditer(r"(?m)^[ \t]*(?:pub(?:\([^)]*\))?\s+)?use\s[^;]*;", code)]


def strip_from_use(text, names):
    """Remove `names` from a `use` item; return the new item text or None when nothing is left."""
    alt = "|".join(map(re.escape, names))
    body = re.sub(r"\s*(?:[A-Za-z_]\w*::)*\b(?:%s)\b(?:\s+as\s+\w+)?\s*,?" % alt, " ", text)
    body = re.sub(r",\s*,", ",", body)
    for _ in range(4):
        body = re.sub(r"(?:[A-Za-z_]\w*::)*\{\s*,?\s*\}\s*,?", " ", body)
        body = re.sub(r"\{\s*,", "{", body)
        body = re.sub(r",\s*\}", "}", body)
    if re.match(r"\s*(pub(\([^)]*\))?\s+)?use\s*;", body):
        return None
    body = re.sub(r"\{\s+", "{", body)
    body = re.sub(r"\s+\}", "}", body)
    return body.strip() if body.strip() != text.strip() else body


def rewrite_text(rel, text, targets, stats, dry=False):
    code = R.blank(text)
    uses = use_item_spans(code)
    edits, added_app = [], set()
    crate = R.crate_of(rel)
    for m in IDENT.finditer(code):
        name = m.group()
        info = targets.get(name)
        if info is None:
            continue
        if any(a <= m.start() < b for a, b in uses):
            continue
        if crate not in SCOPE_CRATES:
            continue
        if is_generic(name):
            before = code[max(0, m.start() - 12):m.start()]
            after = code[m.end():m.end() + 2]
            if GENERIC_BAD_PREV.search(before) or (after[:1] == ":" and after[:2] != "::") or re.match(r"\s*=[^=]", code[m.end():m.end() + 3]):
                stats["skipped"].append((rel, name))
                continue
        start = m.start()
        pm = PATH_SEG.search(code[max(0, start - 80):start])
        if pm and not is_generic(name):
            start -= len(pm.group())
        elif pm:
            pass
        edits.append((start, m.end(), "app().%s.%s" % (info["ctx"], info["field"]), name))
    # use items: drop the names
    for a, b in uses:
        item = code[a:b]
        hit = [n for n in targets if crate in SCOPE_CRATES and re.search(r"\b%s\b" % re.escape(n), item)]
        if hit:
            new = strip_from_use(text[a:b], hit)
            pm = re.match(r"\s*(?:pub\s+)?use\s+((?:[A-Za-z_]\w*::)*cmd)::", item)
            if crate == "root" and pm and "app" not in added_app:
                # the root package imports names explicitly: keep `app` reachable where the static was imported
                added_app.add("app")
                new = (new + eol_of(text) if new else "") + "use %s::app;" % pm.group(1) + ("" if new else eol_of(text))
            edits.append((a, b, new, "use"))
    if not edits:
        return text
    out, pos = [], 0
    for a, b, repl, name in sorted(edits, key=lambda e: e[0]):
        if a < pos:
            continue
        out.append(text[pos:a])
        if repl is None:
            e = eol_of(text)
            b2 = b
            while b2 < len(text) and text[b2] in " \t":
                b2 += 1
            if text.startswith(e, b2):
                b2 += len(e)
            b = b2
        else:
            out.append(repl)
        pos = b
        stats["edits"] += 1
        stats["by_name"][name] = stats["by_name"].get(name, 0) + 1
    out.append(text[pos:])
    return "".join(out)


def delete_defs(path, names, dry):
    text = R.read(path)
    code = R.blank(text)
    found = [s for s in R.module_statics(text, code) if s["name"] in names]
    if not found:
        return 0
    for s in sorted(found, key=lambda s: -s["start"]):
        a, b = definition_block(text, code, s)
        text = text[:a] + text[b:]
    if not dry:
        R.write(path, text)
    return len(found)


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--root", default=ROOT)
    ap.add_argument("--ctx", default="", help="comma separated contexts (default: none)")
    ap.add_argument("--rewrite-only", action="store_true")
    ap.add_argument("--dry-run", action="store_true")
    ap.add_argument("--ambiguous", action="store_true")
    a = ap.parse_args(argv)
    mp = load_map()
    root = a.root
    ctxs = [c for c in a.ctx.split(",") if c]
    stats = dict(edits=0, skipped=[], by_name={})
    if not a.rewrite_only:
        for c in ctxs:
            items, imports, defs = gather(mp, c, root)
            if not items:
                continue
            if not a.dry_run:
                os.makedirs(os.path.join(root, APP_DIR), exist_ok=True)
                R.write(os.path.join(root, APP_DIR, c + ".rs"), render_ctx(mp, c, items, imports))
            for f, names in defs.items():
                delete_defs(os.path.join(root, f), set(names), a.dry_run)
            print("context %s: %d statics from %d files" % (c, len(items), len(defs)))
    targets = {n: v for n, v in mp["statics"].items() if v["ctx"] in ctxs}
    for rel, p in R.rust_files(root, include_tests=True):
        if rel.startswith(APP_DIR + "/mod.rs") or rel.startswith("scripts/"):
            continue
        text = R.read(p)
        new = rewrite_text(rel, text, targets, stats)
        if new != text and not a.dry_run:
            R.write(p, new)
    if not a.dry_run and ctxs:
        write_mod(mp, root)
    print("edits: %d" % stats["edits"])
    if stats["skipped"]:
        print("skipped (generic names that look like locals/fields):")
        for rel, n in stats["skipped"]:
            print("  %s: %s" % (rel, n))
    return 0


if __name__ == "__main__":
    sys.exit(main())
