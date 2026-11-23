"""Bring the `uses` of scripts/msgp_model.json in line with the import lines of the generated `*_gen.rs` files.

The generated files must come out of the generator: their import lines are part of the generation input (the model's `uses`
of each file).  After the glob imports of the generated files were made explicit (and the unused ones removed by the
compiler), this copies the lines between the generated header and the first blank line back into the model, so that
`python scripts/msgp_gen.py --check` sees the same text it would emit.  Only files that exist are touched.

usage: syncgen.py [--write]      (from the repository root)
"""
import os
import sys

ROOT = os.path.abspath(os.environ.get("HUBS_REPO", ".")).replace(chr(92), "/")
sys.path.insert(0, os.path.join(ROOT, "scripts"))
import msgp_gen  # noqa: E402


def uses_of(text):
    lines = text.replace(chr(13) + chr(10), chr(10)).split(chr(10))
    i = 0
    while i < len(lines) and (lines[i].startswith("//!") or lines[i].startswith("#![")):
        i += 1
    out = []
    while i < len(lines) and lines[i].strip() != "":
        out.append(lines[i])
        i += 1
    return out


def main():
    model = msgp_gen.load_model()
    changed = 0
    for path, entry in sorted(model.items()):
        full = os.path.join(ROOT, path)
        if not os.path.exists(full):
            continue
        new = uses_of(msgp_gen.read_text(full))
        if new != entry["uses"]:
            entry["uses"] = new
            changed += 1
    print("model entries with new uses:", changed)
    if "--write" in sys.argv:
        with open(msgp_gen.MODEL, "w", encoding="utf8", newline="") as fh:
            fh.write(msgp_gen.dump_model(model))


if __name__ == "__main__":
    main()
