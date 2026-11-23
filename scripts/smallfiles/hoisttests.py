"""Hoist the external `mod tests;` of removed part_NN slices (DOS-93).

A recut unit whose slices had their own `part_NN_x/tests.rs` ends with several `#[cfg(test)] mod tests;` lines in mod.rs and the
test files stranded in the part folders.  Each `part_NN_x/tests.rs` moves to `<unit>/x_tests.rs` and the n-th declaration becomes
`#[cfg(test)] mod x_tests;` (the part folders are in the order of their numbers, as the declarations were).

usage: hoisttests.py <unit folder> ...
"""
import os
import re
import sys

NL = chr(10)


def hoist(unit):
    parts = sorted(d for d in os.listdir(unit) if re.match(r"part_\d+", d) and os.path.isfile(os.path.join(unit, d, "tests.rs")))
    mod_rs = os.path.join(unit, "mod.rs")
    with open(mod_rs, encoding="utf-8", newline="") as fh:
        text = fh.read()
    decl = "#[cfg(test)]" + NL + "mod tests;"
    if text.count(decl) != len(parts):
        print("SKIP", unit, "declarations", text.count(decl), "folders", len(parts))
        return
    for d in parts:
        stem = re.sub(r"^part_\d+_", "", d) + "_tests"
        os.rename(os.path.join(unit, d, "tests.rs"), os.path.join(unit, stem + ".rs"))
        text = text.replace(decl, "#[cfg(test)]" + NL + "mod %s;" % stem, 1)
        if not os.listdir(os.path.join(unit, d)):
            os.rmdir(os.path.join(unit, d))
    with open(mod_rs, "w", encoding="utf-8", newline="") as fh:
        fh.write(text)
    print("hoisted", len(parts), "in", unit)


for u in sys.argv[1:]:
    hoist(u)
