"""Split a generated `*_gen.rs` file by changing the generation INPUT (scripts/msgp_model.json), then regenerate it.

The model entry of one big generated file is replaced by several entries, one directory `<file stem>/` with a generated file per
group of types; the facade `<file stem>/mod.rs` is hand written (module lines and explicit `pub use` of the top-level items).
The import lines of every new entry are the ones of the old entry that its text uses.

usage: splitmodel.py <model key> [<model key> ...]     (from the repository root; rewrites the model and writes the files)
"""
import os
import re
import sys

ROOT = os.path.abspath(os.environ.get("HUBS_REPO", ".")).replace(chr(92), "/")
sys.path.insert(0, ROOT + "/scripts")
import msgp_gen  # noqa: E402

LIMIT = 250
NL = chr(10)


def snake(name):
    s = re.sub(r"(.)([A-Z][a-z]+)", r"\1_\2", name)
    return re.sub(r"([a-z0-9])([A-Z])", r"\1_\2", s).lower()


def split_uses(uses):
    """[(path prefix, [names])] for `use a::{B, C};` statements, plain lines kept as (line, None)"""
    text = NL.join(uses)
    out = []
    for m in re.finditer(r"use\s+([^;{]+?)::\{([^}]*)\};|use\s+([^;]+);", text):
        if m.group(1):
            out.append((m.group(1).strip(), [n.strip() for n in m.group(2).split(",") if n.strip()]))
        else:
            out.append((m.group(3).strip(), None))
    return out


def uses_for(parsed, body):
    lines = []
    for prefix, names in parsed:
        if names is None:
            last = prefix.split("::")[-1].split(" as ")[-1].strip()
            if re.search(r"\b%s\b" % re.escape(last), body):
                lines.append("use %s;" % prefix)
            continue
        keep = [n for n in names if re.search(r"\b%s\b" % re.escape(n.split(" as ")[-1]), body)]
        if not keep:
            continue
        if len(keep) == 1:
            lines.append("use %s::%s;" % (prefix, keep[0]))
        else:
            one = "use %s::{%s};" % (prefix, ", ".join(keep))
            if len(one) <= 110:
                lines.append(one)
            else:
                body_lines, cur = [], ""
                for n in keep:
                    if len(cur) + len(n) + 7 > 100:
                        body_lines.append("    " + cur.strip())
                        cur = ""
                    cur += n + ", "
                body_lines.append("    " + cur.strip())
                lines.append("use %s::{" % prefix + NL + NL.join(body_lines) + NL + "};")
    return lines


def split_entry(model, key):
    entry = model[key]
    parsed = split_uses(entry["uses"])
    sizes = []
    for spec in entry["types"]:
        one = dict(entry, types=[spec], uses=[])
        sizes.append(msgp_gen.render_file(one, "").count(NL) - 4)
    groups, cur, size = [], [], 0
    for spec, n in zip(entry["types"], sizes):
        if cur and size + n > LIMIT:
            groups.append(cur)
            cur, size = [], 0
        cur.append(spec)
        size += n
    if cur:
        groups.append(cur)
    stem = key[:-3]
    os.makedirs(ROOT + "/" + stem, exist_ok=True)
    exports = []
    mods = []
    for group in groups:
        name = snake(group[0]["rust"]) + "_gen"
        newkey = "%s/%s.rs" % (stem, name)
        new = dict(entry, types=group, uses=[])
        body = msgp_gen.render_file(new, "")
        new["uses"] = uses_for(parsed, body)
        model[newkey] = new
        text = msgp_gen.render_file(new, "")
        with open(ROOT + "/" + newkey, "w", encoding="utf8", newline="") as fh:
            fh.write(text)
        mods.append(name)
        for m in re.finditer(r"^pub(?:\(crate\))?\s+(?:fn|const|struct|enum|type|static)\s+([A-Za-z_][A-Za-z0-9_]*)", text, re.M):
            exports.append((name, m.group(0).split()[0], m.group(1)))
    del model[key]
    os.remove(ROOT + "/" + key)
    facade = []
    doc = "//! msgp codecs of the types of %s (generated files of this folder: scripts/msgp_gen.py, model scripts/msgp_model.json)." % ", ".join(entry["sources"])
    facade.append(doc)
    for name in mods:
        facade.append("mod %s;" % name)
    for name, vis, item in exports:
        facade.append("%s use %s::%s;" % ("pub(crate)" if "crate" in vis else "pub", name, item))
    with open(ROOT + "/" + stem + "/mod.rs", "w", encoding="utf8", newline="") as fh:
        fh.write(NL.join(facade) + NL)
    print(key, "->", len(mods), "generated files,", len(exports), "re-exported items")


def main():
    model = msgp_gen.load_model()
    for key in sys.argv[1:]:
        split_entry(model, key)
    with open(msgp_gen.MODEL, "w", encoding="utf8", newline="") as fh:
        fh.write(msgp_gen.dump_model(model))


if __name__ == "__main__":
    main()
