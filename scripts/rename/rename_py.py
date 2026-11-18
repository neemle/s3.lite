#!/usr/bin/env python3
"""Bring the code generators that print Rust source (scripts/msgp_gen.py) to the new names: every `msgp::Name`, `.Name(` and
`pub fn Name` inside the generator is looked up in the rename map of the run (`.rename-report/rename-map.tsv`: group, old, new, count)
and replaced when the name was renamed.  Usage: rename_py.py <rename-map.tsv> <file.py>..."""
import re, sys

m = {}
for line in open(sys.argv[1], encoding='utf8'):
    f = line.rstrip('\n').split('\t')
    if len(f) >= 3 and f[0] in ('fn', 'const', 'type', 'field'):
        m.setdefault(f[0], {})[f[1]] = f[2]

PATS = [
    (re.compile(r'(msgp::)([A-Za-z_][A-Za-z0-9_]*)'), ('fn', 'const', 'type')),
    (re.compile(r'(\.)([A-Z][A-Za-z0-9_]*)(?=\()'), ('fn',)),
    (re.compile(r'(pub fn )([A-Za-z_][A-Za-z0-9_]*)'), ('fn',)),
    (re.compile(r'(\bfn )([A-Z][A-Za-z0-9_]*)'), ('fn',)),
]
total = 0
for path in sys.argv[2:]:
    s = open(path, encoding='utf8', newline='').read()
    for pat, groups in PATS:
        def sub(mo):
            global total
            for g in groups:
                if mo.group(2) in m.get(g, {}):
                    total += 1
                    return mo.group(1) + m[g][mo.group(2)]
            return mo.group(0)
        s = pat.sub(sub, s)
    open(path, 'w', encoding='utf8', newline='').write(s)
print('rename_py: %d replacements' % total)
