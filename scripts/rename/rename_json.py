#!/usr/bin/env python3
"""Bring the name-keyed JSON files of the repo ratchets to the new names: every quoted `"Name"` of the given files that is the old name
of a renamed static (group `const`, also `fn`/`type` for the few statics that are not consts) in the rename map of the run
(`.rename-report/rename-map.tsv`: group, old, new, count) is replaced, text for text, so that the formatting of the file stays.
Used for scripts/appstate/allowlist.json and scripts/appstate/map.json (scripts/appstate/globals_census.py finds a static by its name).
Usage: rename_json.py <rename-map.tsv> <file.json>.."""
import re, sys

m = {}
for line in open(sys.argv[1], encoding='utf8'):
    f = line.rstrip('\n').split('\t')
    if len(f) >= 3 and f[0] in ('const', 'fn', 'type'):
        m.setdefault(f[1], f[2])   # const first: statics are consts to rustc

total = 0
for path in sys.argv[2:]:
    s = open(path, encoding='utf8', newline='').read()
    def sub(mo):
        global total
        old = mo.group(1)
        if old in m:
            total += 1
            return '"' + m[old] + '"'
        return mo.group(0)
    s = re.sub(r'"([A-Za-z_][A-Za-z0-9_]*)"', sub, s)
    open(path, 'w', encoding='utf8', newline='').write(s)
print(f'rename_json: {total} replacements')
